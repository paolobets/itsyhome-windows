//! Il Focus nel ponte (G2, Task 3; spec Focus + Musica §6 e §7): il modulo con una vita sua
//! (`ModuloFocus`, che implementa `moduli::modulo::Modulo`), le azioni della carta (e della pagina,
//! G2.5), il salvataggio della corsa, la fine con la sveglia singola dei moduli e, come riserva, col
//! controllo da 5 s dei servizi (D27), la ripresa dopo il riavvio (D7) e lo spegnimento dal modulo
//! (D14).
//!
//! Le decisioni sono le funzioni pure di `moduli::focus`; qui solo lo stato e i passaggi. Il tempo è
//! quello di muro (D2), letto da un `Orologio` iniettato (fisso nei test). Gli effetti di una
//! modalità (Non disturbare interno, pausa della musica, ritirata, guardiano) `ModuloFocus` non li
//! esegue mai: li mette in coda (`CambioEffetto`) e il ponte la svuota con `focus_applica_effetti`
//! **fuori** da ogni prestito di `moduli_vivi` (D26), passandoli a `EffettiFocus` (finto nei test,
//! vincolo a; quello vero è `EffettiIsola`, G2.4).

use super::{scrivi_se_cambia, Ponte};
use crate::arbitro::{Attivita, Fatto, Rovescia};
use crate::avvisi::TipoAvviso;
use crate::moduli::focus::{self, Adesso, Corsa, Effetti, Modalita, Regole, Tempo};
use crate::moduli::modulo::{attivo, Modulo};
use crate::moduli::{Identita, Riassunto, FOCUS};
use casa_core::config::{ConfigFocus, ConfigOggi};
use slint::Model;
use std::any::Any;
use std::cell::{Cell, RefMut};
use std::time::{Duration, Instant};

/// L'ora di adesso per il Focus: in produzione `chrono::Local::now()`, nei test un valore fisso.
pub type Orologio = Box<dyn Fn() -> Adesso>;

/// Un cambio di effetto messo in coda da `ModuloFocus` (D26).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CambioEffetto {
    NonDisturbare(bool),
    PausaMusica,
    Ritirata(bool),
    Guardiano(bool),
}

/// Chi esegue gli effetti di una modalità (vincolo a: nei test un finto che annota). Lo tiene il
/// ponte; li chiama solo `Ponte::focus_applica_effetti`, fuori dai prestiti di `moduli_vivi`.
pub trait EffettiFocus {
    fn non_disturbare(&self, acceso: bool);
    fn pausa_musica(&self);
    fn ritirata(&self, acceso: bool);
    fn guardiano(&self, acceso: bool);
}

/// Gli effetti veri (G2.4), tutti interni a isola tranne la pausa della musica (voluta e una
/// tantum, D6): il Non disturbare e la ritirata come fonti dei servizi di sistema (D5: lo Stop
/// spegne solo la fonte del Focus), la pausa attraverso la Musica del ponte. Senza servizi (nei
/// test, o dopo `servizi::spegni`) Non disturbare e ritirata non fanno nulla.
pub struct EffettiIsola;

impl EffettiFocus for EffettiIsola {
    fn non_disturbare(&self, acceso: bool) {
        crate::sistema::servizi::focus_non_disturbare(acceso);
    }

    /// C6: la Musica esiste solo su Windows (e nei test); altrove nessuna pausa.
    fn pausa_musica(&self) {
        #[cfg(any(windows, test))]
        if let Some(p) = super::ponte() {
            p.musica_pausa();
        }
    }

    fn ritirata(&self, acceso: bool) {
        crate::sistema::servizi::focus_ritirata(acceso);
    }

    /// G3.3 (C5): «Blocca…» accende e spegne il guardiano del ponte. Il guardiano esiste solo su
    /// Windows (C13); altrove nulla.
    fn guardiano(&self, acceso: bool) {
        #[cfg(any(windows, test))]
        if let Some(p) = super::ponte() {
            p.guardiano_da_focus(acceso);
        }
        #[cfg(not(any(windows, test)))]
        let _ = acceso;
    }
}

/// Il conto alla rovescia della pillola resta ancorato allo stesso istante finché il tempo di muro
/// non se ne discosta di più di questo (la sospensione del PC, un orologio spostato): così due
/// calcoli a pochi millisecondi di distanza danno la stessa vista e la pillola non si riscrive.
const TOLLERANZA_FINE: Duration = Duration::from_secs(1);

/// Il Focus: la modalità scelta, le regole delle quattro modalità, la corsa (se c'è), gli effetti
/// accesi da questa corsa (`accesi`: lo Stop spegne solo quelli, T4), la coda dei cambi per il
/// ponte e il fatto «Focus finito» non ancora visto.
pub struct ModuloFocus {
    orologio: Orologio,
    windows: bool,
    scelta: Modalita,
    regole: [Regole; 4],
    corsa: Option<Corsa>,
    accesi: Effetti,
    coda: Vec<CambioEffetto>,
    fatto: Option<Fatto>,
    /// L'istante della fine dato l'ultima volta alla pillola (vedi `TOLLERANZA_FINE`).
    fine_mostrata: Cell<Option<Instant>>,
}

/// Ciò che la pagina Focus mostra, calcolato dentro il prestito di `moduli_vivi` e scritto fuori
/// (D26). `corre`: c'è una corsa che scorre (il timer della pagina serve).
pub struct PaginaFocus {
    pub righe: Vec<crate::RigaModuloUi>,
    pub dettaglio: focus::DettaglioFocus,
    pub fuoco: usize,
    pub riassunto: Riassunto,
    pub corre: bool,
}

fn indice(m: Modalita) -> usize {
    Modalita::TUTTE.iter().position(|x| *x == m).unwrap_or(0)
}

impl ModuloFocus {
    /// Dalla configurazione salvata (limiti applicati da `moduli::focus`, T11): la scelta, le regole
    /// e la corsa non finita (D7). Nessun effetto finché non si avvia. `windows`: in produzione
    /// `cfg!(windows)` (C6): fuori da Windows niente pausa della musica né guardiano.
    pub fn nuovo(config: &ConfigFocus, orologio: Orologio, windows: bool) -> ModuloFocus {
        let adesso = orologio();
        ModuloFocus {
            scelta: focus::scelta_da_config(config),
            regole: Modalita::TUTTE.map(|m| focus::regole_da_config(config, m)),
            corsa: focus::corsa_da_config(config, adesso.unix_ms),
            orologio,
            windows,
            accesi: Effetti::default(),
            coda: Vec::new(),
            fatto: None,
            fine_mostrata: Cell::new(None),
        }
    }

    /// La corsa in corso (che scorre o in pausa).
    pub fn corsa(&self) -> Option<&Corsa> {
        self.corsa.as_ref()
    }

    /// La modalità scelta da fermo.
    pub fn scelta(&self) -> Modalita {
        self.scelta
    }

    /// Le regole di una modalità.
    pub fn regole(&self, m: Modalita) -> Regole {
        self.regole[indice(m)]
    }

    /// La pagina (G2.5): le quattro righe, il dettaglio, la riga scelta (la modalità che corre, o
    /// quella scelta da fermo) e il riassunto della carta (la testata dice il suo `r1.fatto`).
    /// Fuori da Windows «Blocca…» e la musica non ci sono (D11). G3.3: `siti` sono i nomi dei siti
    /// accesi in «Blocca…» e `oggi` i conteggi salvati del guardiano: su Windows (dove il guardiano
    /// esiste) il piede dice quelli di oggi (D20, C20), altrove niente.
    pub fn pagina(&self, siti: &[&str], oggi: &ConfigOggi) -> PaginaFocus {
        let adesso = (self.orologio)();
        let scelta = self.scelta();
        let regole = self.regole(scelta);
        let corsa = self.corsa.as_ref();
        #[cfg(any(windows, test))]
        let conteggi = self.windows.then(|| crate::moduli::guardiano::conteggi_di(oggi, &data_locale(adesso.locale)));
        #[cfg(not(any(windows, test)))]
        let conteggi = {
            let _ = oggi;
            None
        };
        PaginaFocus {
            righe: focus::righe_pagina(corsa),
            dettaglio: focus::dettaglio(scelta, &regole, corsa, adesso, self.windows, siti, conteggi),
            fuoco: indice(corsa.map_or(scelta, |c| c.modalita)),
            riassunto: focus::riassunto(scelta, &regole, corsa, adesso),
            corre: corsa.is_some_and(|c| matches!(c.tempo, Tempo::Corre { .. })),
        }
    }

    /// Accende gli effetti dovuti per `regole` (`focus::effetti`) e li annota in `accesi`. La pausa
    /// della musica entra in coda solo con `pausa` (l'avvio vero, mai la ripresa dopo un riavvio,
    /// D7) e non resta «accesa»: è una tantum e non si spegne (D6).
    fn accendi(&mut self, regole: &Regole, pausa: bool) {
        let e = focus::effetti(regole, self.windows);
        if e.solo_claude {
            self.coda.push(CambioEffetto::NonDisturbare(true));
        }
        if e.pausa_musica && pausa {
            self.coda.push(CambioEffetto::PausaMusica);
        }
        if e.ritirata {
            self.coda.push(CambioEffetto::Ritirata(true));
        }
        if e.guardiano {
            self.coda.push(CambioEffetto::Guardiano(true));
        }
        self.accesi = Effetti { pausa_musica: false, ..e };
    }

    /// T4: mette in coda lo spegnimento di ciò che questa corsa ha acceso, e solo di quello. La
    /// chiama ogni uscita: Stop, fine, Focus spento, uscita da isola.
    fn togli_effetti(&mut self) {
        let a = std::mem::take(&mut self.accesi);
        if a.solo_claude {
            self.coda.push(CambioEffetto::NonDisturbare(false));
        }
        if a.ritirata {
            self.coda.push(CambioEffetto::Ritirata(false));
        }
        if a.guardiano {
            self.coda.push(CambioEffetto::Guardiano(false));
        }
    }

    /// D26: la coda dei cambi, svuotata (la esegue il ponte).
    pub fn prendi_effetti(&mut self) -> Vec<CambioEffetto> {
        std::mem::take(&mut self.coda)
    }

    /// La corsa che scorre è arrivata alla fine secondo il tempo di muro (anche se la sveglia non è
    /// scattata, per esempio dopo la sospensione del PC, D27): diventa il fatto «Focus finito»
    /// (D12) e gli effetti vanno in coda da togliere. Vero solo se è appena finita: una seconda
    /// chiamata non fa un altro fatto.
    pub fn controlla_fine(&mut self, ora: Instant) -> bool {
        let adesso = (self.orologio)();
        match self.corsa {
            Some(c) if focus::finita(&c, adesso.unix_ms) => {
                self.fatto = Some(focus::fatto(&c, ora));
                self.corsa = None;
                self.fine_mostrata.set(None);
                self.togli_effetti();
                true
            }
            _ => false,
        }
    }

    /// Un'azione della carta o della pagina; vero se l'id è del Focus. Prima di tutto una corsa che
    /// il tempo di muro dice finita si chiude (col suo fatto): «+5 min», la pausa o l'avvio non la
    /// fanno mai ripartire (Ruling 10: finita = fine). Gli interruttori valgono per la modalità
    /// scelta e non si cambiano mentre corre (spec §7.2); fuori da Windows «blocca» e «musica» non
    /// esistono (D11) e si ignorano. `ora`: l'istante del chiamante (per il fatto di una corsa
    /// finita).
    pub fn esegui(&mut self, azione: &str, riga: &str, ora: Instant) -> bool {
        self.controlla_fine(ora);
        let adesso = (self.orologio)();
        let ms = adesso.unix_ms;
        match azione {
            focus::AVVIA => {
                if self.corsa.is_none() {
                    let regole = self.regole[indice(self.scelta)];
                    self.corsa = Some(focus::avvia(self.scelta, regole, adesso));
                    // Una corsa nuova sostituisce un «Focus finito» non ancora visto.
                    self.fatto = None;
                    self.accendi(&regole, true);
                }
            }
            focus::FERMA => {
                if self.corsa.take().is_some() {
                    self.togli_effetti();
                }
            }
            focus::PAUSA => self.corsa = self.corsa.map(|c| focus::pausa(c, ms)),
            focus::RIPRENDI => self.corsa = self.corsa.map(|c| focus::riprendi(c, ms)),
            focus::PIU_CINQUE => self.corsa = self.corsa.map(|c| focus::piu_cinque(c, ms)),
            // In corsa la scelta non cambia (revisione di G2.5): la riga scelta è la modalità che
            // corre, e un clic su un'altra non deve cambiare in silenzio quella salvata.
            focus::SCEGLI => {
                if let Some(m) = Modalita::da_id(riga).filter(|_| self.corsa.is_none()) {
                    self.scelta = m;
                }
            }
            focus::INTERRUTTORE => {
                if self.corsa.is_none() {
                    let r = &mut self.regole[indice(self.scelta)];
                    match riga {
                        "blocca" if self.windows => r.blocca = !r.blocca,
                        "solo_claude" => r.solo_claude = !r.solo_claude,
                        "musica" if self.windows => r.musica = !r.musica,
                        _ => {}
                    }
                }
            }
            _ => return false,
        }
        // Il tempo della corsa può essere cambiato: la pillola riparte dall'ora di fine vera.
        self.fine_mostrata.set(None);
        true
    }

    /// La rotella sul tempo (D8): solo da fermo, sulla modalità scelta.
    pub fn ruota(&mut self, scatti: i32, ora: Instant) {
        self.controlla_fine(ora);
        if self.corsa.is_none() {
            let i = indice(self.scelta);
            self.regole[i] = focus::ruota(self.regole[i], scatti);
        }
    }

    /// C7: ciò che si salva, cioè solo scelta, regole e corsa, copiato: il ponte lo scrive fuori dal
    /// prestito di `moduli_vivi` (D26).
    pub fn da_salvare(&self) -> (Modalita, [Regole; 4], Option<Corsa>) {
        (self.scelta, self.regole, self.corsa)
    }

    /// Il tempo di muro e l'istante della fine mostrata dalla pillola si sono discostati (la
    /// sospensione del PC ferma `Instant` ma non il muro, o un orologio spostato): l'ancora si
    /// dimentica e la prossima attività riparte dal tempo di muro. Vero se va ricalcolata.
    fn ancora_vecchia(&self, ora: Instant) -> bool {
        let (Some(c), Some(fine)) = (self.corsa, self.fine_mostrata.get()) else { return false };
        if !matches!(c.tempo, Tempo::Corre { .. }) {
            return false;
        }
        let rimasto = Duration::from_millis(focus::rimasto_ms(&c, (self.orologio)().unix_ms).min(focus::TETTO_MS) as u64);
        let vera = ora + rimasto;
        let scarto = if vera > fine { vera - fine } else { fine - vera };
        if scarto > TOLLERANZA_FINE {
            self.fine_mostrata.set(None);
            return true;
        }
        false
    }
}

impl Modulo for ModuloFocus {
    fn identita(&self) -> &'static Identita {
        &FOCUS
    }

    /// Una corsa ripresa dopo il riavvio (D7) rimette i suoi effetti, senza la pausa della musica
    /// (non si ripete). Riacceso da MODULI non c'è corsa: nulla.
    fn avvia(&mut self) {
        if let Some(c) = self.corsa {
            if self.accesi == Effetti::default() {
                self.accendi(&c.regole, false);
            }
        }
    }

    /// D14: il Focus spento mentre corre è uno Stop: effetti tolti, corsa cancellata (anche dal
    /// disco, la salva il ponte), niente fatto.
    fn ferma(&mut self) {
        self.togli_effetti();
        self.corsa = None;
        self.fatto = None;
        self.fine_mostrata.set(None);
    }

    fn riassunto(&self, _ora: Instant) -> Riassunto {
        let i = indice(self.scelta);
        focus::riassunto(self.scelta, &self.regole[i], self.corsa.as_ref(), (self.orologio)())
    }

    /// Il contratto `Modulo::azione` non porta l'istante: qui si prende adesso. Il ponte non passa
    /// di qui (le azioni del Focus vanno a `focus_esegui`, con l'ora del chiamante).
    fn azione(&mut self, id: &str) -> bool {
        self.esegui(id, "", Instant::now())
    }

    /// L'attività della corsa, col conto alla rovescia ancorato (`TOLLERANZA_FINE`): la fine
    /// dell'istante resta quella già data finché il tempo di muro non se ne discosta.
    fn attivita(&self, ora: Instant) -> Vec<Attivita> {
        let Some(mut a) = focus::attivita(self.corsa.as_ref(), (self.orologio)(), ora) else { return Vec::new() };
        if let Some(Rovescia::Fino(fine)) = a.rovescia {
            let ancorata = match self.fine_mostrata.get() {
                Some(prima) if (if fine > prima { fine - prima } else { prima - fine }) <= TOLLERANZA_FINE => prima,
                _ => fine,
            };
            self.fine_mostrata.set(Some(ancorata));
            a.rovescia = Some(Rovescia::Fino(ancorata));
            let durata = Duration::from_millis(self.corsa.map_or(0, |c| c.durata_ms.clamp(0, focus::TETTO_MS)) as u64);
            a.iniziata = ancorata.checked_sub(durata).unwrap_or(a.iniziata);
        }
        vec![a]
    }

    /// La fine della corsa che scorre: la sveglia singola dei moduli scatta allora.
    fn prossimo_cambio(&self, _ora: Instant) -> Option<Duration> {
        let c = self.corsa?;
        matches!(c.tempo, Tempo::Corre { .. })
            .then(|| Duration::from_millis(focus::rimasto_ms(&c, (self.orologio)().unix_ms).min(focus::TETTO_MS) as u64))
    }

    fn fatti(&self, _ora: Instant) -> Vec<Fatto> {
        self.fatto.iter().cloned().collect()
    }

    /// D12: visto, il modulo lascia il fatto (la sfumatura è del ponte).
    fn fatti_visti(&mut self) {
        self.fatto = None;
    }
}

/// L'ora di adesso vera: ms Unix e ora locale (chrono), con lo scarto dal tempo universale
/// **nell'ora locale data** (C33).
fn adesso_vero() -> Adesso {
    let ora = chrono::Local::now();
    Adesso { unix_ms: ora.timestamp_millis(), locale: ora.naive_local(), scarto: scarto_locale }
}

/// Minuti a est del tempo universale nell'ora locale `l` (nell'ora che non esiste o è doppia la
/// prima; se non si sa, quello di adesso).
fn scarto_locale(l: chrono::NaiveDateTime) -> i32 {
    use chrono::{Local, TimeZone};
    // Un `match` e non `map_or`: l'ora di adesso si legge solo se serve (clippy 1.101 la crede
    // economica e chiederebbe `map_or`, che la leggerebbe sempre).
    match Local.offset_from_local_datetime(&l).earliest() {
        Some(o) => o.local_minus_utc() / 60,
        None => Local::now().offset().local_minus_utc() / 60,
    }
}

/// La data locale «AAAA-MM-GG» dei conteggi del guardiano (D20).
#[cfg(any(windows, test))]
fn data_locale(l: chrono::NaiveDateTime) -> String {
    l.format("%Y-%m-%d").to_string()
}

/// All'avvio (revisione finale G2, I1): `poi` (l'installazione del Focus) dopo `attesa`, la
/// finestra winit della pillola. In Slint 1.18 nasce pigra, al primo giro del ciclo eventi dopo
/// `show`: prima, la ritirata di un Gioco ripreso segnerebbe la linea senza darle i clic passanti
/// (`clic_passanti` su una finestra che non c'è non fa nulla) e la fascia 300 × 5 prenderebbe i
/// clic per tutto il Gioco. `poi` parte qualunque sia l'esito dell'attesa: un errore non deve
/// lasciare la carta in attesa e la corsa salvata né ripresa né tolta.
pub async fn dopo<T>(attesa: impl std::future::Future<Output = T>, poi: impl FnOnce()) {
    let _ = attesa.await;
    poi();
}

impl Ponte {
    /// All'avvio, da `main`, dopo i servizi (gli effetti di una corsa ripresa li trovano) e dopo
    /// che la finestra della pillola esiste (`dopo`, revisione finale G2, I1): il Focus
    /// entra fra i moduli vivi con l'orologio vero e gli effetti veri (`EffettiIsola`, che il ponte
    /// ha già dalla nascita).
    pub fn avvia_focus(&self) {
        self.installa_focus(Box::new(adesso_vero), cfg!(windows));
    }

    /// Il Focus fra i moduli vivi: si avvia se è acceso nella configurazione (una corsa ripresa
    /// rimette i suoi effetti, D7); spento, una corsa rimasta sul disco si scarta (D14).
    fn installa_focus(&self, orologio: Orologio, windows: bool) {
        let config = self.casa.con_config(|c| c.focus.clone());
        let mut m = ModuloFocus::nuovo(&config, orologio, windows);
        if self.casa.con_config(|c| attivo(&c.moduli, FOCUS.id)) {
            m.avvia();
        } else {
            m.ferma();
        }
        self.moduli_vivi.borrow_mut().push(Box::new(m));
        self.focus_dopo_il_cambio(Instant::now());
    }

    /// Il Focus fra i moduli vivi, se c'è.
    fn focus(&self) -> Option<RefMut<'_, ModuloFocus>> {
        RefMut::filter_map(self.moduli_vivi.borrow_mut(), |vivi| {
            vivi.iter_mut().find_map(|m| (m.as_mut() as &mut dyn Any).downcast_mut::<ModuloFocus>())
        })
        .ok()
    }

    /// Un Focus è cominciato e non è finito, anche se è in pausa. A modulo spento no.
    #[cfg(windows)]
    pub(super) fn focus_in_corso(&self) -> bool {
        self.focus().is_some_and(|m| m.corsa().is_some())
    }

    /// Dopo ogni cambio del Focus, fuori dal prestito: gli effetti, il salvataggio (solo se cambia:
    /// `aggiorna_config` non scrive nulla di uguale), la carta (solo se il riassunto cambia), la
    /// pillola e la sveglia singola.
    fn focus_dopo_il_cambio(&self, ora: Instant) {
        self.focus_applica_effetti();
        self.focus_salva();
        self.moduli_aggiorna(FOCUS.id);
        self.segui_pagina_focus();
        self.aggiorna_umore_a(ora);
        self.arma_sveglia_moduli(ora);
    }

    /// Il pannello nuovo (`riempi`): i tre modelli fissi del dettaglio e la rotella sul valore.
    pub(super) fn focus_nel_pannello(&self, p: &crate::Pannello) {
        p.set_focus_ordine(slint::ModelRc::from(self.focus_ordine.clone()));
        p.set_focus_dettaglio(self.dettaglio_ui(&focus::DettaglioFocus::default()));
        p.on_ruota_valore(|modulo, scatti| {
            if let Some(ponte) = super::ponte() {
                if modulo == FOCUS.id {
                    ponte.focus_ruota(scatti);
                }
            }
        });
    }

    /// Il dettaglio per Slint: i due modelli fissi riscritti riga per riga (solo quelle cambiate)
    /// e la struttura che li porta, sempre gli stessi (si confronta per puntatore).
    fn dettaglio_ui(&self, d: &focus::DettaglioFocus) -> crate::DettaglioValoreUi {
        use crate::{InterruttoreDettaglioUi, PulsanteDettaglioUi};
        let pulsanti = d
            .pulsanti
            .iter()
            .map(|(id, testo, primario)| PulsanteDettaglioUi { id: (*id).into(), testo: testo.into(), primario: *primario })
            .collect();
        let interruttori = d
            .interruttori
            .iter()
            .map(|(id, icona, testo, acceso, attivo)| InterruttoreDettaglioUi {
                id: (*id).into(),
                icona: crate::pannello::icona(icona),
                testo: testo.into(),
                acceso: *acceso,
                attivo: *attivo,
            })
            .collect();
        let n = super::aggiorna_modello(&self.focus_pulsanti, pulsanti) + super::aggiorna_modello(&self.focus_interruttori, interruttori);
        self.casa.diagnosi().conta_n(casa_core::diagnosi::Contatore::ui_righe, n);
        crate::DettaglioValoreUi {
            valore: d.valore.as_str().into(),
            narratore_valore: d.narratore_valore.as_str().into(),
            sotto: d.sotto.as_str().into(),
            ruotabile: d.ruotabile,
            pulsanti: slint::ModelRc::from(self.focus_pulsanti.clone()),
            interruttori: slint::ModelRc::from(self.focus_interruttori.clone()),
            nota: d.nota.as_str().into(),
            piede: d.piede.as_str().into(),
        }
    }

    /// La pagina Focus si scrive (se aperta) e il suo timer segue (D13). Da ogni punto in cui può
    /// cambiare: un'azione, la rotella, la fine, la vista, il Focus acceso o spento.
    pub(super) fn segui_pagina_focus(&self) {
        let corre = self.scrivi_pagina_focus();
        match corre {
            true if !self.timer_pagina_focus.running() => {
                self.timer_pagina_focus.start(slint::TimerMode::Repeated, Duration::from_secs(1), || {
                    if let Some(p) = super::ponte() {
                        p.pagina_focus_al_secondo();
                    }
                });
            }
            false if self.timer_pagina_focus.running() => self.timer_pagina_focus.stop(),
            _ => {}
        }
    }

    /// Il giro del timer della pagina: prima la fine (se il muro dice finita: fatto, effetti, e da
    /// lì la pagina e il timer seguono), poi il valore che corre.
    fn pagina_focus_al_secondo(&self) {
        self.focus_controlla_fine();
        self.segui_pagina_focus();
    }

    /// Scrive la pagina Focus, solo se aperta e solo ciò che cambia: prima di chi sono le righe
    /// (`elenco-modulo` «focus») e il nome dell'elenco, poi le righe, la riga scelta, la testata (il
    /// `r1.fatto` della carta) e il dettaglio. Vero se la pagina è aperta con una corsa che scorre
    /// (il timer della pagina serve); col Focus spento la pagina resta com'è e il timer no.
    ///
    /// Le righe sono di chi lo dice `elenco-modulo`: si legge dal pannello vivo. Regge perché
    /// `pannello_chiuso` trova sempre il pannello ancora vivo (chiude la pagina con
    /// `vista_pagina("")` prima di dimenticarlo) e un pannello nuovo riparte dai valori di serie.
    /// Con la vista Agenti già chiesta (`vista_claude`, prima che il `vista-cambiata` differito di
    /// Slint chiuda questa pagina) non si scrive nulla: le righe sono di Agenti.
    fn scrivi_pagina_focus(&self) -> bool {
        if self.pagina_aperta.get() != Some(FOCUS.id) || self.vista_claude.get() {
            return false;
        }
        let Some(p) = self.pannello.borrow().upgrade() else { return false };
        // I siti accesi in «Blocca…» e i conteggi del guardiano, letti fuori dal prestito (D26).
        let (siti, oggi) = self.casa.con_config(|c| {
            let siti: Vec<&'static str> = focus::siti_accesi(c.focus.guardiano.siti.as_deref()).map(|s| s.nome).collect();
            (siti, c.focus.oggi.clone())
        });
        let Some(pagina) = self.focus().map(|m| m.pagina(&siti, &oggi)) else { return false };
        scrivi_se_cambia(p.get_elenco_modulo(), FOCUS.id.into(), |v| p.set_elenco_modulo(v));
        scrivi_se_cambia(p.get_nome_elenco(), "Modalità".into(), |v| p.set_nome_elenco(v));
        let n = super::aggiorna_modello(&self.elenco_righe, pagina.righe);
        self.casa.diagnosi().conta_n(casa_core::diagnosi::Contatore::ui_righe, n);
        scrivi_se_cambia(p.get_elenco_fuoco(), pagina.fuoco as i32, |v| p.set_elenco_fuoco(v));
        let sintesi = crate::SintesiUi {
            tono: crate::moduli::registro::tono_ui(pagina.riassunto.tono),
            titolo: pagina.riassunto.r1.fatto.as_str().into(),
            azione_icona: crate::pannello::icona("nessuna"),
            ..Default::default()
        };
        scrivi_se_cambia(p.get_elenco_sintesi(), sintesi, |v| p.set_elenco_sintesi(v));
        let ordine = focus::ordine_dettaglio(&pagina.dettaglio);
        let dettaglio = self.dettaglio_ui(&pagina.dettaglio);
        scrivi_se_cambia(p.get_focus_dettaglio(), dettaglio, |v| p.set_focus_dettaglio(v));
        super::aggiorna_modello(&self.focus_ordine, ordine);
        pagina.corre && self.casa.con_config(|c| attivo(&c.moduli, FOCUS.id))
    }

    /// La pagina Focus si chiude (altra vista, pannello chiuso): le sue righe, se sono ancora sue,
    /// si tolgono (quelle di Agenti, già scritte da `vista_claude`, restano), e il timer si ferma.
    pub(super) fn chiudi_pagina_focus(&self) {
        if let Some(p) = self.pannello.borrow().upgrade() {
            if p.get_elenco_modulo() == FOCUS.id && self.elenco_righe.row_count() > 0 {
                self.elenco_righe.set_vec(Vec::new());
            }
        }
        self.timer_pagina_focus.stop();
    }

    /// G3.3: la data di oggi per i conteggi del guardiano, dallo stesso orologio del Focus che la
    /// pagina usa per leggerli (fisso nei test); senza Focus (o col Focus in prestito) l'ora
    /// locale vera.
    #[cfg(any(windows, test))]
    pub(super) fn focus_data_di_oggi(&self) -> String {
        let dal_focus = self.moduli_vivi.try_borrow().ok().and_then(|vivi| {
            vivi.iter().find_map(|m| (m.as_ref() as &dyn Any).downcast_ref::<ModuloFocus>().map(|f| (f.orologio)().locale))
        });
        data_locale(dal_focus.unwrap_or_else(|| chrono::Local::now().naive_local()))
    }

    /// Scelta, regole e corsa del Focus nella configurazione (C7), se cambiano.
    /// Lo stato si copia dentro il prestito di `moduli_vivi` e si scrive fuori (D26).
    pub(super) fn focus_salva(&self) {
        let Some((scelta, regole, corsa)) = self.focus().map(|m| m.da_salvare()) else { return };
        self.casa.aggiorna_config(|c| focus::in_config(scelta, &regole, corsa.as_ref(), &mut c.focus));
    }

    /// Un'azione del Focus dalla carta (riga vuota) o dalla pagina; salva se qualcosa cambia. Col
    /// Focus spento non fa nulla (non c'è carta, ma un'azione arrivata tardi non deve avviarlo).
    pub fn focus_esegui(&self, azione: &str, riga: &str, ora: Instant) {
        if !self.casa.con_config(|c| attivo(&c.moduli, FOCUS.id)) {
            return;
        }
        let eseguita = self.focus().is_some_and(|mut m| m.esegui(azione, riga, ora));
        if !eseguita {
            eprintln!("azione del Focus sconosciuta: {azione}");
        }
        self.focus_dopo_il_cambio(ora);
    }

    /// La rotella sul tempo della pagina (D8); col Focus spento nulla.
    pub fn focus_ruota(&self, scatti: i32) {
        if !self.casa.con_config(|c| attivo(&c.moduli, FOCUS.id)) {
            return;
        }
        let ora = Instant::now();
        if let Some(mut m) = self.focus() {
            m.ruota(scatti, ora);
        }
        self.focus_dopo_il_cambio(ora);
    }

    /// Dal controllo da 5 s dei servizi (D27): senza corsa nulla. Una corsa che il tempo di muro dice
    /// finita si chiude col suo fatto anche se la sveglia singola non è scattata (sospensione del
    /// PC); una che corre ancora, ma col conto della pillola rimasto indietro, si ricalcola.
    pub fn focus_controlla_fine(&self) {
        self.focus_controlla_fine_alle(Instant::now());
    }

    pub(crate) fn focus_controlla_fine_alle(&self, ora: Instant) {
        let (finita, vecchia) = match self.focus() {
            Some(mut m) if m.corsa().is_some() => {
                let finita = m.controlla_fine(ora);
                (finita, !finita && m.ancora_vecchia(ora))
            }
            _ => return,
        };
        if finita {
            // D11: «Focus finito» suona qui (se la regola lo dice), non con un'azione di Paolo.
            self.avvisa_fatto(TipoAvviso::FocusFinito, ora);
            self.focus_dopo_il_cambio(ora);
        } else if vecchia {
            self.aggiorna_umore_a(ora);
            self.arma_sveglia_moduli(ora);
        }
    }

    /// La sveglia singola dei moduli è scattata: prima la fine del Focus (fatto ed effetti), poi il
    /// resto lo fa chi chiama (carte, pillola, sveglia dopo).
    pub(super) fn focus_alla_sveglia(&self, ora: Instant) {
        let finita = self.focus().is_some_and(|mut m| m.controlla_fine(ora));
        if finita {
            self.avvisa_fatto(TipoAvviso::FocusFinito, ora);
            self.focus_applica_effetti();
            self.focus_salva();
            self.segui_pagina_focus();
        }
    }

    /// All'uscita da isola, prima di spegnere i servizi: effetti tolti (T4), la corsa resta sul
    /// disco e riprende al prossimo avvio (D7).
    pub fn focus_all_uscita(&self) {
        // Il velo del guardiano aperto si chiude senza scelta (anche col guardiano «sempre»).
        #[cfg(any(windows, test))]
        self.guardiano_chiudi_senza_scelta();
        if let Some(mut m) = self.focus() {
            m.togli_effetti();
        }
        self.focus_applica_effetti();
    }

    /// D26: svuota la coda del Focus e la esegue, fuori da ogni prestito di `moduli_vivi`.
    pub(super) fn focus_applica_effetti(&self) {
        let coda = match self.focus() {
            Some(mut m) => m.prendi_effetti(),
            None => return,
        };
        if coda.is_empty() {
            return;
        }
        let effetti = self.effetti_focus.borrow();
        for c in coda {
            match c {
                CambioEffetto::NonDisturbare(si) => effetti.non_disturbare(si),
                CambioEffetto::PausaMusica => effetti.pausa_musica(),
                CambioEffetto::Ritirata(si) => effetti.ritirata(si),
                CambioEffetto::Guardiano(si) => effetti.guardiano(si),
            }
        }
    }

    /// C9: il Focus passa il suo stesso Non disturbare con una corsa (la sua attività) o col fatto
    /// «Focus finito» non ancora visto.
    pub(super) fn focus_passa(attivita: &[Attivita], fatti: &[Fatto]) -> Option<&'static str> {
        let corsa = attivita.iter().any(|a| a.modulo == FOCUS.id);
        let finito = fatti.iter().any(|f| f.modulo == FOCUS.id && f.visto_alle.is_none());
        (corsa || finito).then_some(FOCUS.id)
    }

    /// C5: il Focus nel ponte di prova con l'orologio `adesso` ed effetti a scelta (quelli veri di
    /// G2.4 e G3.3 passano di qui).
    #[cfg(test)]
    pub(crate) fn con_focus_con(&self, adesso: std::rc::Rc<Cell<Adesso>>, windows: bool, effetti: Box<dyn EffettiFocus>) {
        *self.effetti_focus.borrow_mut() = effetti;
        self.installa_focus(Box::new(move || adesso.get()), windows);
    }

    /// Il Focus nel ponte di prova col finto che annota gli effetti («non_disturbare true»,
    /// «pausa_musica», …), che restituisce.
    #[cfg(test)]
    pub(crate) fn con_focus(&self, adesso: std::rc::Rc<Cell<Adesso>>) -> std::rc::Rc<std::cell::RefCell<Vec<String>>> {
        let annotati = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        self.con_focus_con(adesso, cfg!(windows), Box::new(test::Annota(annotati.clone())));
        annotati
    }
}

#[cfg(test)]
pub(crate) mod test {
    use super::*;
    use crate::arbitro::Mostra;
    use crate::moduli::focus::{predefinite, AVVIA, FERMA, INTERRUTTORE, PAUSA, PIU_CINQUE, RIPRENDI, SCEGLI};
    use crate::ponte::test::{ponte_di_prova, ponte_di_prova_con};
    use crate::Pannello;
    use casa_core::config::{Config, Extra};
    use chrono::{NaiveDate, NaiveDateTime};
    use slint::Model;
    use std::cell::RefCell;
    use std::rc::Rc;

    const MIN: i64 = 60_000;

    /// Il finto degli effetti: annota ogni chiamata.
    pub(crate) struct Annota(pub(crate) Rc<RefCell<Vec<String>>>);
    impl EffettiFocus for Annota {
        fn non_disturbare(&self, acceso: bool) {
            self.0.borrow_mut().push(format!("non_disturbare {acceso}"));
        }
        fn pausa_musica(&self) {
            self.0.borrow_mut().push("pausa_musica".into());
        }
        fn ritirata(&self, acceso: bool) {
            self.0.borrow_mut().push(format!("ritirata {acceso}"));
        }
        fn guardiano(&self, acceso: bool) {
            self.0.borrow_mut().push(format!("guardiano {acceso}"));
        }
    }

    /// C30: il finto che annota e poi percorre i percorsi veri del ponte: il Non disturbare per
    /// `Ponte::non_disturbare` (lo stesso di `servizi::applica`: `aggiorna_umore` →
    /// `attivita_e_fatti`), la pausa per `Ponte::musica_pausa` (col servizio media finto della
    /// Musica); ritirata e guardiano vanno a `EffettiIsola`, che senza servizi non fa nulla.
    struct EffettiDiProva {
        ponte: std::rc::Weak<Ponte>,
        annota: Rc<RefCell<Vec<String>>>,
    }

    impl EffettiFocus for EffettiDiProva {
        fn non_disturbare(&self, acceso: bool) {
            self.annota.borrow_mut().push(format!("non_disturbare {acceso}"));
            if let Some(p) = self.ponte.upgrade() {
                p.non_disturbare(acceso);
            }
        }
        fn pausa_musica(&self) {
            self.annota.borrow_mut().push("pausa_musica".into());
            if let Some(p) = self.ponte.upgrade() {
                p.musica_pausa();
            }
        }
        fn ritirata(&self, acceso: bool) {
            self.annota.borrow_mut().push(format!("ritirata {acceso}"));
            EffettiIsola.ritirata(acceso);
        }
        fn guardiano(&self, acceso: bool) {
            self.annota.borrow_mut().push(format!("guardiano {acceso}"));
            EffettiIsola.guardiano(acceso);
        }
    }

    /// Il Focus nel ponte di prova con `EffettiDiProva`, come su Windows (`windows = true`: anche
    /// la pausa della musica, su ogni sistema).
    fn con_effetti_di_prova(p: &Rc<Ponte>, adesso: Rc<Cell<Adesso>>) -> Rc<RefCell<Vec<String>>> {
        let annota = Rc::new(RefCell::new(Vec::new()));
        p.con_focus_con(adesso, true, Box::new(EffettiDiProva { ponte: Rc::downgrade(p), annota: annota.clone() }));
        annota
    }

    /// Quante volte il servizio media finto ha ricevuto `comando`.
    fn comandi(media: &RefCell<Vec<String>>, comando: &str) -> usize {
        media.borrow().iter().filter(|c| *c == comando).count()
    }

    fn suona() -> crate::sistema::media::LetturaMedia {
        crate::sistema::media::LetturaMedia {
            titolo: "Yellow".into(),
            artista: "Queen".into(),
            app_id: "Spotify.exe".into(),
            riproduzione: Some(crate::moduli::musica::Riproduzione::Suona),
            tempo: None,
            copertina: None,
        }
    }

    fn scarto_fisso(_: NaiveDateTime) -> i32 {
        60
    }

    /// Il 15/12/2026 alle `h`:`m` locali, un'ora a est del tempo universale.
    fn alle(h: u32, m: u32) -> Adesso {
        let locale = NaiveDate::from_ymd_opt(2026, 12, 15).unwrap().and_hms_opt(h, m, 0).unwrap();
        Adesso { unix_ms: locale.and_utc().timestamp_millis() - 60 * MIN, locale, scarto: scarto_fisso }
    }

    fn orologio(a: Adesso) -> Rc<Cell<Adesso>> {
        Rc::new(Cell::new(a))
    }

    /// Il tempo di muro va avanti di `ms` (l'`Instant` del ponte no: come durante la sospensione).
    fn avanza(o: &Cell<Adesso>, ms: i64) {
        let a = o.get();
        o.set(Adesso { unix_ms: a.unix_ms + ms, locale: a.locale + chrono::TimeDelta::milliseconds(ms), scarto: a.scarto });
    }

    fn mostra(p: &Ponte) -> Option<Mostra> {
        p.mostrato.borrow().as_ref().map(|v| v.mostra.clone())
    }

    fn pannello(p: &Ponte) -> Pannello {
        let pannello = Pannello::new().expect("pannello");
        p.riempi(&pannello);
        p.pannello_aperto(&pannello);
        pannello
    }

    fn carta(pn: &Pannello) -> Option<(String, String)> {
        pn.get_moduli().iter().find(|m| m.id == "focus").map(|m| (m.titolo.to_string(), m.sec.to_string()))
    }

    fn corsa_salvata(p: &Ponte) -> Option<casa_core::config::ConfigCorsa> {
        p.casa.con_config(|c| c.focus.corsa.clone())
    }

    fn annotati(e: &RefCell<Vec<String>>) -> Vec<String> {
        std::mem::take(&mut *e.borrow_mut())
    }

    /// Gli effetti di Lavoro: su Windows anche il guardiano.
    fn lavoro_acceso(acceso: bool) -> Vec<String> {
        let mut v = vec![format!("non_disturbare {acceso}")];
        if cfg!(windows) {
            v.push(format!("guardiano {acceso}"));
        }
        v
    }

    /// La configurazione con una corsa salvata, come la scriverebbe il Focus.
    fn config_con(c: Corsa) -> String {
        let mut focus = ConfigFocus::default();
        focus::in_config(Modalita::Lavoro, &Modalita::TUTTE.map(predefinite), Some(&c), &mut focus);
        serde_json::to_string(&Config { focus, ..Config::default() }).unwrap()
    }

    fn evento_claude(p: &Ponte) {
        use claude_hook::evento::{EventoHook, TipoEvento};
        let e = EventoHook {
            sessione: "a".into(),
            tipo: TipoEvento::UserPromptSubmit,
            cartella: "cartella-a".into(),
            strumento: None,
            notifica: None,
            errore: None,
            riassunto: None,
        };
        p.claude_evento(e, 1, Instant::now());
    }

    /// «Avvia» dalla carta: la carta dice la modalità e l'ora di fine, la pillola l'attività del
    /// Focus, gli effetti di Lavoro si accendono e la corsa si salva.
    #[test]
    fn avvio_dalla_carta() {
        let (_s, p, _pillola, _d) = ponte_di_prova();
        let ora = orologio(alle(14, 52));
        let effetti = p.con_focus(ora.clone());
        let pn = pannello(&p);
        assert_eq!(carta(&pn), Some(("Pronto".into(), "Lavoro · 50 min".into())));
        assert!(annotati(&effetti).is_empty(), "fermo nessun effetto");
        p.azione_modulo("focus", AVVIA);
        assert_eq!(carta(&pn), Some(("Lavoro".into(), "fino alle 15:42".into())));
        assert!(matches!(mostra(&p), Some(Mostra::Attivita { ref id, .. }) if id == "focus"), "{:?}", mostra(&p));
        let v = p.mostrato.borrow().clone().expect("vista");
        assert_eq!((v.modulo, v.nome.as_str()), ("focus", "Lavoro"));
        assert_eq!(annotati(&effetti), lavoro_acceso(true));
        // C8, G2.5: il Focus ha la sua pagina: il clic sulla pillola la apre.
        assert_eq!(p.apertura_dalla_pillola(true), crate::ponte::DallaPillola::Vista("focus"));
        let salvata = corsa_salvata(&p).expect("la corsa salvata");
        assert_eq!((salvata.id.as_str(), salvata.fine_ms), ("lavoro", Some(alle(14, 52).unix_ms + 50 * MIN)));
        // Un secondo «Avvia» non fa una corsa nuova né accende di nuovo.
        p.azione_modulo("focus", AVVIA);
        assert!(annotati(&effetti).is_empty());
        // La sveglia singola dei moduli è armata alla fine.
        assert!(p.sveglia_moduli.running());
        let intervallo = p.sveglia_moduli.interval();
        assert!(intervallo > Duration::from_secs(49 * 60) && intervallo <= Duration::from_secs(50 * 60) + super::super::MARGINE_SVEGLIA, "{intervallo:?}");
    }

    /// D25: col Non disturbare acceso (la fonte del Focus) e Lavoro in corsa la pillola mostra
    /// l'attività del Focus; senza corsa resta a riposo.
    #[test]
    fn timer_visibile_col_suo_non_disturbare() {
        let (_s, p, _pillola, _d) = ponte_di_prova();
        let _effetti = p.con_focus(orologio(alle(14, 52)));
        p.non_disturbare(true);
        assert_eq!(mostra(&p), Some(Mostra::Riposo { puntino: None }));
        p.azione_modulo("focus", AVVIA);
        assert!(matches!(mostra(&p), Some(Mostra::Attivita { ref id, .. }) if id == "focus"), "{:?}", mostra(&p));
        // Anche in pausa il conto (fermo) si vede.
        p.azione_modulo("focus", PAUSA);
        assert!(matches!(mostra(&p), Some(Mostra::Attivita { ref id, .. }) if id == "focus"), "{:?}", mostra(&p));
    }

    /// A fine corsa scatta la sveglia singola: «Focus finito» nella pillola, effetti spenti, carta
    /// «Pronto», nessuna corsa sul disco.
    #[test]
    fn fine_naturale_col_fatto() {
        let (_s, p, _pillola, _d) = ponte_di_prova();
        let ora = orologio(alle(14, 52));
        let effetti = p.con_focus(ora.clone());
        let pn = pannello(&p);
        p.azione_modulo("focus", AVVIA);
        annotati(&effetti);
        avanza(&ora, 50 * MIN);
        p.sveglia_moduli_scattata_alle(Instant::now());
        assert!(matches!(mostra(&p), Some(Mostra::Fatto { ref id, visto_alle: None }) if id == "focus"), "{:?}", mostra(&p));
        let v = p.mostrato.borrow().clone().expect("vista");
        assert_eq!((v.nome.as_str(), v.dettaglio.as_str()), ("Focus finito", "Lavoro in 50:00"));
        assert_eq!(p.apertura_dalla_pillola(true), crate::ponte::DallaPillola::Vista("focus"), "C8: il fatto apre la pagina");
        assert_eq!(annotati(&effetti), lavoro_acceso(false));
        assert_eq!(carta(&pn), Some(("Pronto".into(), "Lavoro · 50 min".into())));
        assert_eq!(corsa_salvata(&p), None);
        // Nessuna sveglia: il fatto non scade da solo.
        assert!(!p.sveglia_moduli.running());
    }

    /// C9: col Non disturbare manuale la corsa che finisce mostra «Focus finito»; visto (pannello
    /// chiuso), la pillola torna a riposo.
    #[test]
    fn focus_finito_col_non_disturbare() {
        let (_s, p, _pillola, _d) = ponte_di_prova();
        let ora = orologio(alle(14, 52));
        let _effetti = p.con_focus(ora.clone());
        p.non_disturbare(true);
        p.azione_modulo("focus", AVVIA);
        avanza(&ora, 50 * MIN);
        let t = Instant::now();
        p.sveglia_moduli_scattata_alle(t);
        assert!(matches!(mostra(&p), Some(Mostra::Fatto { ref id, .. }) if id == "focus"), "{:?}", mostra(&p));
        p.segna_visti_i_fatti(t);
        p.aggiorna_umore_a(t);
        assert_eq!(mostra(&p), Some(Mostra::Riposo { puntino: None }));
        assert!(p.focus().is_some_and(|m| m.fatto.is_none()), "il modulo ha lasciato il fatto");
    }

    /// «Ferma»: nessun fatto, effetti spenti, corsa tolta dal disco.
    #[test]
    fn ferma_senza_fatto() {
        let (_s, p, _pillola, _d) = ponte_di_prova();
        let effetti = p.con_focus(orologio(alle(14, 52)));
        let pn = pannello(&p);
        p.azione_modulo("focus", AVVIA);
        annotati(&effetti);
        p.azione_modulo("focus", FERMA);
        assert_eq!(annotati(&effetti), lavoro_acceso(false));
        assert!(p.attivita_e_fatti(Instant::now()).1.is_empty(), "nessun fatto");
        assert_eq!(mostra(&p), Some(Mostra::Riposo { puntino: None }));
        assert_eq!(carta(&pn), Some(("Pronto".into(), "Lavoro · 50 min".into())));
        assert_eq!(corsa_salvata(&p), None);
        assert!(!p.sveglia_moduli.running());
    }

    /// D7: una corsa salvata e non finita (Sonno, fra 20 min) riprende col suo tempo e coi suoi
    /// effetti, senza la pausa della musica.
    #[test]
    fn corsa_ripresa_dopo_il_riavvio() {
        let adesso = alle(6, 40);
        let sonno = Corsa {
            modalita: Modalita::Sonno,
            regole: predefinite(Modalita::Sonno),
            tempo: Tempo::Corre { fine_ms: adesso.unix_ms + 20 * MIN },
            durata_ms: 8 * 60 * MIN,
        };
        // Il modulo da solo, su Windows (dove il Sonno metterebbe in pausa la musica).
        let config: Config = serde_json::from_str(&config_con(sonno)).unwrap();
        let mut m = ModuloFocus::nuovo(&config.focus, Box::new(move || adesso), true);
        m.avvia();
        assert_eq!(m.corsa().map(|c| focus::rimasto_ms(c, adesso.unix_ms)), Some(20 * MIN));
        assert_eq!(m.prendi_effetti(), [CambioEffetto::NonDisturbare(true)], "senza pausa della musica");
        m.avvia();
        assert!(m.prendi_effetti().is_empty(), "una seconda volta nulla");

        // Nel ponte.
        let (_s, p, _pillola, _d) = ponte_di_prova_con(Some(&config_con(sonno)));
        let effetti = p.con_focus(orologio(adesso));
        let pn = pannello(&p);
        assert_eq!(annotati(&effetti), ["non_disturbare true"]);
        assert_eq!(carta(&pn), Some(("Sonno".into(), "fino alle 7:00".into())));
        assert!(matches!(mostra(&p), Some(Mostra::Attivita { ref id, .. }) if id == "focus"), "{:?}", mostra(&p));
        assert!(corsa_salvata(&p).is_some(), "la corsa resta salvata");
    }

    /// Revisione finale G2, I1: all'avvio il Focus si installa solo dopo l'attesa della finestra
    /// della pillola (`dopo`): un Gioco ripreso chiede la ritirata (e con lei i clic passanti)
    /// quando c'è una finestra vera a cui darla, non prima. Un'attesa finita male non lo ferma.
    #[test]
    fn focus_all_avvio_dopo_la_finestra() {
        use std::future::Future;
        use std::pin::{pin, Pin};
        use std::task::{Context, Poll, Waker};
        /// La finestra che «nasce» al secondo giro, con un errore: l'esito non conta.
        struct Finestra(bool);
        impl Future for Finestra {
            type Output = Result<(), ()>;
            fn poll(mut self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<Self::Output> {
                if self.0 {
                    Poll::Ready(Err(()))
                } else {
                    self.0 = true;
                    Poll::Pending
                }
            }
        }
        let adesso = alle(14, 52);
        let gioco = Corsa {
            modalita: Modalita::Gioco,
            regole: predefinite(Modalita::Gioco),
            tempo: Tempo::Corre { fine_ms: adesso.unix_ms + 60 * MIN },
            durata_ms: 120 * MIN,
        };
        let (_s, p, _pillola, _d) = ponte_di_prova_con(Some(&config_con(gioco)));
        let effetti = Rc::new(RefCell::new(Vec::new()));
        let (q, e) = (p.clone(), effetti.clone());
        let mut avvio = pin!(dopo(Finestra(false), move || q.con_focus_con(orologio(adesso), true, Box::new(Annota(e)))));
        let mut cx = Context::from_waker(Waker::noop());
        assert!(avvio.as_mut().poll(&mut cx).is_pending());
        assert!(p.focus().is_none(), "il Focus non c'è finché la finestra non esiste");
        assert!(annotati(&effetti).is_empty(), "nessun effetto prima della finestra");
        assert!(avvio.as_mut().poll(&mut cx).is_ready());
        assert!(p.focus().is_some(), "installato anche se l'attesa è finita con un errore");
        assert!(annotati(&effetti).contains(&"ritirata true".to_owned()), "il Gioco ripreso si ritira ora");
    }

    /// D7: una corsa finita mentre isola era chiusa torna «Pronto», senza fatto né effetti.
    #[test]
    fn finita_a_isola_chiusa_senza_fatto() {
        let adesso = alle(14, 52);
        let vecchia = Corsa {
            modalita: Modalita::Lavoro,
            regole: predefinite(Modalita::Lavoro),
            tempo: Tempo::Corre { fine_ms: adesso.unix_ms - 5 * MIN },
            durata_ms: 50 * MIN,
        };
        let (_s, p, _pillola, _d) = ponte_di_prova_con(Some(&config_con(vecchia)));
        let effetti = p.con_focus(orologio(adesso));
        let pn = pannello(&p);
        assert_eq!(carta(&pn), Some(("Pronto".into(), "Lavoro · 50 min".into())));
        assert!(p.attivita_e_fatti(Instant::now()).1.is_empty(), "nessun fatto");
        assert!(annotati(&effetti).is_empty(), "nessun effetto");
        assert_eq!(mostra(&p), Some(Mostra::Riposo { puntino: None }));
        assert_eq!(corsa_salvata(&p), None, "la corsa finita sparisce dal disco");
    }

    /// D14: il Focus spento mentre corre è uno Stop: effetti spenti, corsa tolta dal disco, niente
    /// attività né carta. Una corsa sul disco col Focus spento si scarta all'avvio.
    #[test]
    fn spegnere_il_focus_ferma_la_corsa() {
        let (_s, p, _pillola, _d) = ponte_di_prova();
        let effetti = p.con_focus(orologio(alle(14, 52)));
        let pn = pannello(&p);
        p.azione_modulo("focus", AVVIA);
        annotati(&effetti);
        p.cambia_modulo_attivo("focus", false);
        assert_eq!(annotati(&effetti), lavoro_acceso(false));
        assert_eq!(corsa_salvata(&p), None);
        assert!(p.attivita_e_fatti(Instant::now()).0.is_empty() && p.attivita_e_fatti(Instant::now()).1.is_empty());
        assert_eq!(carta(&pn), None, "nessuna carta");
        assert_eq!(mostra(&p), Some(Mostra::Riposo { puntino: None }));
        assert!(!p.sveglia_moduli.running());
        // Spento, un'azione (dalla pagina, G2.5) non fa partire nulla.
        p.focus_esegui(AVVIA, "", Instant::now());
        assert!(annotati(&effetti).is_empty() && corsa_salvata(&p).is_none());
        assert!(p.focus().is_some_and(|m| m.corsa().is_none()));
        // Riacceso: pronto, senza effetti.
        p.cambia_modulo_attivo("focus", true);
        assert!(annotati(&effetti).is_empty());
        assert_eq!(carta(&pn), Some(("Pronto".into(), "Lavoro · 50 min".into())));

        // Spento sul disco con una corsa: la corsa si scarta e nulla si accende.
        let adesso = alle(14, 52);
        let corsa = Corsa {
            modalita: Modalita::Lavoro,
            regole: predefinite(Modalita::Lavoro),
            tempo: Tempo::Corre { fine_ms: adesso.unix_ms + 10 * MIN },
            durata_ms: 50 * MIN,
        };
        let mut config: Config = serde_json::from_str(&config_con(corsa)).unwrap();
        config.moduli = vec![casa_core::config::ConfigModulo { id: "focus".into(), fissato: true, attivo: false, extra: Extra::new() }];
        let (_s2, p2, _pillola2, _d2) = ponte_di_prova_con(Some(&serde_json::to_string(&config).unwrap()));
        let effetti = p2.con_focus(orologio(adesso));
        assert!(annotati(&effetti).is_empty());
        assert_eq!(corsa_salvata(&p2), None);
        assert!(p2.attivita_e_fatti(Instant::now()).0.is_empty());
    }

    /// D27: dopo la sospensione la sveglia di Slint può non scattare. Il controllo da 5 s chiude la
    /// corsa col fatto; una seconda chiamata non ne fa un altro né spegne di nuovo.
    #[test]
    fn sveglia_dopo_la_sospensione() {
        let (_s, p, _pillola, _d) = ponte_di_prova();
        let ora = orologio(alle(14, 52));
        let effetti = p.con_focus(ora.clone());
        p.azione_modulo("focus", AVVIA);
        annotati(&effetti);
        avanza(&ora, 50 * MIN + 2 * 60 * MIN);
        p.focus_controlla_fine();
        assert!(matches!(mostra(&p), Some(Mostra::Fatto { ref id, .. }) if id == "focus"), "{:?}", mostra(&p));
        assert_eq!(annotati(&effetti), lavoro_acceso(false));
        assert_eq!(corsa_salvata(&p), None);
        p.focus_controlla_fine();
        assert_eq!(p.attivita_e_fatti(Instant::now()).1.len(), 1, "un solo fatto");
        assert!(annotati(&effetti).is_empty());
        // Senza corsa il controllo non fa nulla.
        p.focus_controlla_fine();
        assert_eq!(p.attivita_e_fatti(Instant::now()).1.len(), 1);
    }

    /// Dopo la sospensione (il muro avanza, l'`Instant` no) il conto della pillola si riallinea al
    /// controllo da 5 s; a pochi millisecondi di distanza, invece, la vista non cambia.
    #[test]
    fn conto_riallineato_al_tempo_di_muro() {
        let (_s, p, _pillola, _d) = ponte_di_prova();
        let ora = orologio(alle(14, 52));
        let _effetti = p.con_focus(ora.clone());
        p.azione_modulo("focus", AVVIA);
        let prima = p.mostrato.borrow().clone().expect("vista");
        let t = Instant::now();
        p.aggiorna_umore_a(t + Duration::from_millis(300));
        assert_eq!(p.mostrato.borrow().as_ref(), Some(&prima), "stessa vista a 300 ms (nessuna riscrittura)");
        avanza(&ora, 10 * MIN);
        p.focus_controlla_fine_alle(t);
        let v = p.mostrato.borrow().clone().expect("vista");
        let Some(Rovescia::Fino(fine)) = v.rovescia else { panic!("conto alla rovescia: {:?}", v.rovescia) };
        let resta = fine.saturating_duration_since(t);
        assert!(resta <= Duration::from_secs(40 * 60) && resta > Duration::from_secs(39 * 60), "{resta:?}");
    }

    /// C11: con «Solo Claude» spento (con le regole predefinite non succede: si spegne qui apposta)
    /// e l'ordine predefinito, Claude al lavoro sta davanti al Focus, con «+1». Con «Solo Claude»
    /// acceso (il Non disturbare del Focus attivo) si vede il Focus, con «+1» per Claude.
    #[test]
    fn claude_prima_del_focus() {
        let (_s, p, _pillola, _d) = ponte_di_prova();
        let _effetti = p.con_focus(orologio(alle(14, 52)));
        p.focus_esegui(INTERRUTTORE, "solo_claude", Instant::now());
        assert!(!p.focus().expect("il Focus").regole(Modalita::Lavoro).solo_claude);
        p.azione_modulo("focus", AVVIA);
        evento_claude(&p);
        let v = p.mostrato.borrow().clone().expect("vista");
        assert_eq!((v.modulo, v.altre.as_str()), ("agenti", "+1"), "{:?}", v.mostra);

        let (_s, p, _pillola, _d) = ponte_di_prova();
        let _effetti = p.con_focus(orologio(alle(14, 52)));
        p.azione_modulo("focus", AVVIA);
        // Il Non disturbare che il Focus accende (G2.4); qui gli effetti sono finti.
        p.non_disturbare(true);
        evento_claude(&p);
        let v = p.mostrato.borrow().clone().expect("vista");
        assert_eq!((v.modulo, v.altre.as_str()), ("focus", "+1"), "{:?}", v.mostra);
    }

    /// C4: col registro di Windows (il Focus dopo Agenti) il Focus sta davanti alla Musica che
    /// suona, con «+1».
    #[test]
    fn focus_prima_della_musica() {
        use crate::moduli::musica::Riproduzione;
        use crate::sistema::media::LetturaMedia;
        let (_s, p, _pillola, _d) = ponte_di_prova();
        let _musica = super::super::con_musica::test::con_musica(&p);
        let _effetti = p.con_focus(orologio(alle(14, 52)));
        p.musica_letta(Some(LetturaMedia {
            titolo: "Yellow".into(),
            artista: "Queen".into(),
            app_id: "Spotify.exe".into(),
            riproduzione: Some(Riproduzione::Suona),
            tempo: None,
            copertina: None,
        }));
        assert_eq!(p.registro().ordine_id()[..3], ["agenti", "focus", "musica"]);
        p.azione_modulo("focus", AVVIA);
        let v = p.mostrato.borrow().clone().expect("vista");
        assert_eq!((v.modulo, v.altre.as_str(), v.nome_altre.as_str()), ("focus", "+1", "un'altra attività: Yellow"), "{:?}", v.mostra);
    }

    /// C2: senza sessioni di Claude il timer da un secondo serve per la corsa che scorre mostrata
    /// nella pillola visibile; in pausa o a pillola nascosta no.
    #[test]
    fn timer_della_pillola_al_secondo() {
        let (_s, p, _pillola, _d) = ponte_di_prova();
        let _effetti = p.con_focus(orologio(alle(14, 52)));
        assert!(!p.attivita_serve());
        p.azione_modulo("focus", AVVIA);
        assert!(p.attivita_serve());
        assert!(p.timer_attivita.running());
        assert_eq!(p.timer_attivita.interval(), Duration::from_secs(1));
        p.pillola_visibile(false);
        assert!(!p.attivita_serve(), "nascosta: fermo");
        p.pillola_visibile(true);
        p.azione_modulo("focus", PAUSA);
        assert!(!p.attivita_serve(), "in pausa il conto è fermo");
        assert!(!p.timer_attivita.running());
        p.azione_modulo("focus", RIPRENDI);
        assert!(p.attivita_serve());
    }

    /// Revisione finale G2, M1: Claude al lavoro ma la pillola mostra il Focus in pausa (fermo,
    /// col «+1» di Claude sotto il Non disturbare): niente da ridisegnare al secondo, il timer
    /// resta fermo. Il cronometro di Claude conta solo se è un'attività di Agenti a essere mostrata.
    #[test]
    fn claude_al_lavoro_sotto_il_focus_in_pausa_senza_timer() {
        let (_s, p, _pillola, _d) = ponte_di_prova();
        let _effetti = p.con_focus(orologio(alle(14, 52)));
        p.azione_modulo("focus", AVVIA);
        p.non_disturbare(true);
        p.azione_modulo("focus", PAUSA);
        evento_claude(&p);
        let v = p.mostrato.borrow().clone().expect("vista");
        assert_eq!((v.modulo, v.altre.as_str()), ("focus", "+1"), "{:?}", v.mostra);
        assert!(!p.attivita_serve(), "il Focus in pausa non scorre e Claude non si vede");
        assert!(!p.timer_attivita.running());
        // Il Focus riprende: il conto scorre, il timer torna.
        p.azione_modulo("focus", RIPRENDI);
        assert!(p.timer_attivita.running());
    }

    /// G2.4, Review Focus 3: il Gioco accende Non disturbare e ritirata; lo Stop spegne quelle due
    /// fonti del Focus e nient'altro (che il manuale resti lo provano `fonte_del_focus` e
    /// `ritirata_del_focus` sulle fonti stesse).
    #[test]
    fn stop_rimette_com_era() {
        let (_s, p, _pillola, _d) = ponte_di_prova();
        let effetti = con_effetti_di_prova(&p, orologio(alle(14, 52)));
        p.azione_pagina("focus", SCEGLI, "gioco");
        p.azione_modulo("focus", AVVIA);
        assert_eq!(annotati(&effetti), ["non_disturbare true", "ritirata true"]);
        assert!(p.non_disturbare.get(), "il Non disturbare del ponte acceso");
        p.azione_modulo("focus", FERMA);
        assert_eq!(annotati(&effetti), ["non_disturbare false", "ritirata false"]);
        assert!(!p.non_disturbare.get());
    }

    /// G2.4, D26, C5, C26, C30: gli effetti veri del ponte (Non disturbare → `aggiorna_umore` →
    /// `attivita_e_fatti`, pausa della Musica che riprende `moduli_vivi`) si applicano fuori dai
    /// prestiti, da `azione_modulo`, dallo spegnimento del Focus e dalla sveglia: nessun panico,
    /// e la musica va in pausa una volta sola (solo il Sonno).
    #[test]
    fn effetti_fuori_dal_prestito() {
        let (_s, p, _pillola, _d) = ponte_di_prova();
        let media = super::super::con_musica::test::con_musica(&p);
        p.musica_letta(Some(suona()));
        let ora = orologio(alle(14, 52));
        let effetti = con_effetti_di_prova(&p, ora.clone());
        // Sonno da `azione_modulo`, fermato spegnendo il Focus.
        p.azione_pagina("focus", SCEGLI, "sonno");
        p.azione_modulo("focus", AVVIA);
        assert!(p.non_disturbare.get(), "acceso dal Sonno");
        assert_eq!(comandi(&media, "Pausa"), 1);
        p.cambia_modulo_attivo("focus", false);
        assert!(!p.non_disturbare.get(), "spento col Focus");
        // Una seconda corsa, Lavoro (nessuna pausa della musica), finita dalla sveglia.
        p.cambia_modulo_attivo("focus", true);
        p.azione_pagina("focus", SCEGLI, "lavoro");
        p.azione_modulo("focus", AVVIA);
        assert!(p.non_disturbare.get(), "acceso da Lavoro");
        avanza(&ora, 50 * MIN);
        p.sveglia_moduli_scattata_alle(Instant::now());
        assert!(!p.non_disturbare.get(), "spento alla fine");
        assert!(matches!(mostra(&p), Some(Mostra::Fatto { ref id, .. }) if id == "focus"), "{:?}", mostra(&p));
        assert_eq!(comandi(&media, "Pausa"), 1, "una pausa sola");
        assert_eq!(comandi(&media, "AvviaPausa"), 0);
        assert_eq!(
            annotati(&effetti),
            [
                "non_disturbare true",
                "pausa_musica",
                "non_disturbare false",
                "non_disturbare true",
                "guardiano true",
                "non_disturbare false",
                "guardiano false"
            ]
        );
    }

    /// G2.4, T4: all'uscita da isola ogni effetto acceso si spegne, e la corsa resta sul disco (D7).
    #[test]
    fn uscita_toglie_gli_effetti() {
        let (_s, p, _pillola, _d) = ponte_di_prova();
        let effetti = con_effetti_di_prova(&p, orologio(alle(14, 52)));
        p.azione_modulo("focus", AVVIA);
        assert_eq!(annotati(&effetti), ["non_disturbare true", "guardiano true"]);
        p.focus_all_uscita();
        assert_eq!(annotati(&effetti), ["non_disturbare false", "guardiano false"]);
        assert!(!p.non_disturbare.get());
        assert!(corsa_salvata(&p).is_some(), "la corsa resta nella configurazione");
        p.focus_all_uscita();
        assert!(annotati(&effetti).is_empty(), "una seconda volta nulla");
    }

    /// G2.4, C5, C6, D6: il Sonno con la musica che suona la mette in pausa (`Pausa`, mai
    /// avvia/pausa); lo Stop non la fa ripartire. Con `windows = true` vale su ogni sistema.
    #[test]
    fn sonno_mette_in_pausa_la_musica() {
        let (_s, p, _pillola, _d) = ponte_di_prova();
        let media = super::super::con_musica::test::con_musica(&p);
        p.musica_letta(Some(suona()));
        let effetti = con_effetti_di_prova(&p, orologio(alle(22, 30)));
        p.azione_pagina("focus", SCEGLI, "sonno");
        p.azione_modulo("focus", AVVIA);
        assert_eq!(annotati(&effetti), ["non_disturbare true", "pausa_musica"]);
        assert_eq!(*media.borrow(), ["avvia", "Pausa"]);
        p.azione_modulo("focus", FERMA);
        assert_eq!(annotati(&effetti), ["non_disturbare false"]);
        assert_eq!(*media.borrow(), ["avvia", "Pausa"], "la musica non riparte");
    }

    /// Minor 6 di G2.3: il timer da un secondo della pillola non resta acceso dopo la fine
    /// naturale, lo Stop e lo spegnimento del Focus.
    #[test]
    fn timer_fermo_dopo_ogni_uscita() {
        let (_s, p, _pillola, _d) = ponte_di_prova();
        let ora = orologio(alle(14, 52));
        let _effetti = p.con_focus(ora.clone());
        // Fine naturale.
        p.azione_modulo("focus", AVVIA);
        assert!(p.timer_attivita.running());
        avanza(&ora, 50 * MIN);
        p.sveglia_moduli_scattata_alle(Instant::now());
        assert!(!p.timer_attivita.running(), "dopo la fine");
        // Stop.
        p.azione_modulo("focus", AVVIA);
        assert!(p.timer_attivita.running());
        p.azione_modulo("focus", FERMA);
        assert!(!p.timer_attivita.running(), "dopo lo Stop");
        // Spegnimento.
        p.azione_modulo("focus", AVVIA);
        assert!(p.timer_attivita.running());
        p.cambia_modulo_attivo("focus", false);
        assert!(!p.timer_attivita.running(), "dopo lo spegnimento");
    }

    /// Ruling 10: «+5 min» su una corsa già finita (la sveglia non è ancora scattata) non la fa
    /// ripartire: la corsa si chiude col suo fatto.
    #[test]
    fn piu_cinque_dopo_la_fine_non_riparte() {
        let (_s, p, _pillola, _d) = ponte_di_prova();
        let ora = orologio(alle(14, 52));
        let _effetti = p.con_focus(ora.clone());
        p.azione_modulo("focus", AVVIA);
        avanza(&ora, 50 * MIN + 1000);
        p.azione_modulo("focus", PIU_CINQUE);
        assert!(p.focus().is_some_and(|m| m.corsa().is_none()), "finita resta finita");
        assert!(matches!(mostra(&p), Some(Mostra::Fatto { ref id, .. }) if id == "focus"), "{:?}", mostra(&p));
        assert_eq!(corsa_salvata(&p), None);
        // Anche la pausa di una corsa finita non la congela a zero.
        p.azione_modulo("focus", AVVIA);
        avanza(&ora, 50 * MIN);
        p.azione_modulo("focus", PAUSA);
        assert!(p.focus().is_some_and(|m| m.corsa().is_none()));
    }

    /// Il modulo da solo: la coda degli effetti per modalità e sistema (D5, D6), gli interruttori e
    /// la rotella solo da fermo (spec §7.2), la scelta e il salvataggio (C7).
    #[test]
    fn modulo_coda_interruttori_e_salvataggio() {
        let adesso = alle(14, 52);
        let t = Instant::now();
        let nuovo = |windows| ModuloFocus::nuovo(&ConfigFocus::default(), Box::new(move || adesso), windows);
        let mut m = nuovo(true);
        assert_eq!((m.scelta(), m.corsa()), (Modalita::Lavoro, None));
        assert!(m.esegui(AVVIA, "", t));
        assert_eq!(m.prendi_effetti(), [CambioEffetto::NonDisturbare(true), CambioEffetto::Guardiano(true)]);
        assert!(m.prendi_effetti().is_empty(), "la coda si svuota");
        // Mentre corre interruttori e rotella non cambiano nulla.
        m.esegui(INTERRUTTORE, "solo_claude", t);
        m.ruota(3, t);
        assert_eq!(m.regole(Modalita::Lavoro), predefinite(Modalita::Lavoro));
        m.esegui(FERMA, "", t);
        assert_eq!(m.prendi_effetti(), [CambioEffetto::NonDisturbare(false), CambioEffetto::Guardiano(false)]);
        // Il Sonno su Windows mette in pausa la musica all'avvio, e allo Stop non c'è nulla da
        // «rimettere» per la musica.
        assert!(m.esegui(SCEGLI, "sonno", t));
        m.esegui(AVVIA, "", t);
        assert_eq!(m.prendi_effetti(), [CambioEffetto::NonDisturbare(true), CambioEffetto::PausaMusica]);
        m.esegui(FERMA, "", t);
        assert_eq!(m.prendi_effetti(), [CambioEffetto::NonDisturbare(false)]);
        // Il Gioco: la ritirata.
        m.esegui(SCEGLI, "gioco", t);
        m.esegui(AVVIA, "", t);
        assert_eq!(m.prendi_effetti(), [CambioEffetto::NonDisturbare(true), CambioEffetto::Ritirata(true)]);
        m.ferma();
        assert_eq!(m.prendi_effetti(), [CambioEffetto::NonDisturbare(false), CambioEffetto::Ritirata(false)]);
        // Da fermo interruttori e rotella cambiano le regole della modalità scelta.
        m.esegui(SCEGLI, "lavoro", t);
        m.esegui(INTERRUTTORE, "blocca", t);
        m.ruota(2, t);
        assert_eq!(m.regole(Modalita::Lavoro), focus::Regole { blocca: false, durata: focus::Durata::Minuti(60), ..predefinite(Modalita::Lavoro) });
        m.esegui(SCEGLI, "boh", t);
        assert_eq!(m.scelta(), Modalita::Lavoro, "una modalità sconosciuta non cambia la scelta");
        assert!(!m.esegui("musica.avvia_pausa", "", t), "un'azione d'altri");
        // Il salvataggio: la scelta, le regole cambiate, la corsa.
        m.esegui(AVVIA, "", t);
        let mut c = ConfigFocus::default();
        let (scelta, regole, corsa) = m.da_salvare();
        focus::in_config(scelta, &regole, corsa.as_ref(), &mut c);
        assert_eq!(c.scelta, "", "Lavoro è già quella di serie");
        assert_eq!(c.modalita.len(), 1);
        assert_eq!(c.corsa.as_ref().map(|k| k.fine_ms), Some(Some(adesso.unix_ms + 60 * MIN)));
        // Fuori da Windows: niente guardiano, e «blocca» e «musica» non esistono.
        let mut fuori = nuovo(false);
        fuori.esegui(INTERRUTTORE, "blocca", t);
        fuori.esegui(INTERRUTTORE, "musica", t);
        assert_eq!(fuori.regole(Modalita::Lavoro), predefinite(Modalita::Lavoro));
        fuori.esegui(AVVIA, "", t);
        assert_eq!(fuori.prendi_effetti(), [CambioEffetto::NonDisturbare(true)]);
    }

    /// Il pannello passa alla vista `vista` come fa il clic su una scheda.
    fn vai(p: &Ponte, pn: &Pannello, vista: &str) {
        pn.set_vista(vista.into());
        p.vista_cambiata(pn);
    }

    fn valore(pn: &Pannello) -> String {
        pn.get_focus_dettaglio().valore.to_string()
    }

    /// D13: il timer da un secondo della pagina gira solo a pagina aperta con la corsa che scorre,
    /// e al suo giro il valore che corre si riscrive. In pausa, con la pagina lasciata o col
    /// pannello chiuso è fermo; a riposo non c'è.
    #[test]
    fn timer_della_pagina_solo_se_serve() {
        let (_s, p, _pillola, _d) = ponte_di_prova();
        let ora = orologio(alle(14, 52));
        let _effetti = p.con_focus(ora.clone());
        let pn = pannello(&p);
        assert!(!p.timer_pagina_focus.running(), "a riposo nessun timer");
        // «Avvia» dalla carta, a pagina chiusa: la carta non ha cronometro, nessun timer.
        p.azione_modulo("focus", AVVIA);
        assert!(!p.timer_pagina_focus.running(), "pagina chiusa");
        vai(&p, &pn, "focus");
        assert!(p.timer_pagina_focus.running(), "pagina aperta, corsa che scorre");
        assert_eq!(p.timer_pagina_focus.interval(), Duration::from_secs(1));
        assert_eq!(valore(&pn), "50:00");
        avanza(&ora, 10_000);
        p.pagina_focus_al_secondo();
        assert_eq!(valore(&pn), "49:50", "il giro del timer riscrive il valore");
        p.azione_pagina("focus", PAUSA, "");
        assert!(!p.timer_pagina_focus.running(), "in pausa");
        p.azione_pagina("focus", RIPRENDI, "");
        assert!(p.timer_pagina_focus.running());
        vai(&p, &pn, "agenti");
        assert!(!p.timer_pagina_focus.running(), "pagina lasciata");
        vai(&p, &pn, "focus");
        assert!(p.timer_pagina_focus.running());
        p.pannello_chiuso();
        assert!(!p.timer_pagina_focus.running(), "pannello chiuso");
        // Riaperto sulla pagina: riparte; la fine naturale lo ferma.
        p.chiedi_vista("focus");
        p.pannello_aperto(&pn);
        assert!(p.timer_pagina_focus.running());
        avanza(&ora, 50 * MIN);
        p.pagina_focus_al_secondo();
        assert!(!p.timer_pagina_focus.running(), "finita");
        assert_eq!(valore(&pn), "50:00", "la pagina torna «Pronto»");
        assert_eq!(pn.get_focus_dettaglio().pulsanti.row_data(0).map(|b| b.testo.to_string()), Some("Avvia".into()));
    }

    /// G2.5 (D8): «focus.scegli studio» e la rotella (+2) dalla pagina si salvano: la scelta è
    /// Studio e Studio dura 35 minuti. In corsa la rotella non cambia nulla.
    #[test]
    fn scegli_e_ruota_si_salvano() {
        let (_s, p, _pillola, _d) = ponte_di_prova();
        let _effetti = p.con_focus(orologio(alle(14, 52)));
        let pn = pannello(&p);
        vai(&p, &pn, "focus");
        pn.invoke_azione_pagina("focus".into(), SCEGLI.into(), "studio".into());
        pn.invoke_ruota_valore("focus".into(), 2);
        let salvata = p.casa.con_config(|c| c.focus.clone());
        assert_eq!(salvata.scelta, "studio");
        assert_eq!(salvata.modalita.iter().find(|m| m.id == "studio").and_then(|m| m.minuti), Some(35));
        assert_eq!((valore(&pn), pn.get_elenco_fuoco()), ("35:00".into(), 1), "la pagina segue");
        // Un'altra pagina non muove il Focus.
        pn.invoke_ruota_valore("casa".into(), 2);
        assert_eq!(valore(&pn), "35:00");
        // In corsa la rotella non cambia nulla.
        pn.invoke_azione_pagina("focus".into(), AVVIA.into(), "".into());
        pn.invoke_ruota_valore("focus".into(), 3);
        let salvata = p.casa.con_config(|c| c.focus.clone());
        assert_eq!(salvata.modalita.iter().find(|m| m.id == "studio").and_then(|m| m.minuti), Some(35));
        assert_eq!(salvata.corsa.as_ref().map(|c| c.durata_ms), Some(35 * MIN));
        assert_eq!(valore(&pn), "35:00");
    }

    /// C10 di D10: Agenti → Focus → Agenti. A ogni passo `elenco-modulo`, il nome dell'elenco e
    /// le righe sono quelli della vista aperta; un evento delle sessioni di Claude a pagina Focus
    /// aperta non tocca le righe. Per i percorsi veri: il cambio di vista e il pannello che si apre
    /// su una vista chiesta.
    #[test]
    fn agenti_poi_focus_poi_agenti() {
        let (_s, p, _pillola, _d) = ponte_di_prova();
        let _effetti = p.con_focus(orologio(alle(14, 52)));
        p.casa.aggiorna_config(|c| c.claude.collegato = true);
        evento_claude(&p);
        let pn = pannello(&p);
        let ids = |pn: &Pannello| pn.get_elenco_righe().iter().map(|r| r.id.to_string()).collect::<Vec<_>>();
        let quadro = |pn: &Pannello| (pn.get_elenco_modulo().to_string(), pn.get_nome_elenco().to_string());
        let sessioni = vec![crate::claude::id_sessione("a")];
        let modalita: Vec<String> = Modalita::TUTTE.iter().map(|m| m.id().to_owned()).collect();
        vai(&p, &pn, "agenti");
        assert_eq!(quadro(&pn), ("agenti".into(), "Sessioni".into()));
        assert_eq!(ids(&pn), sessioni);
        vai(&p, &pn, "focus");
        assert_eq!(quadro(&pn), ("focus".into(), "Modalità".into()));
        assert_eq!(ids(&pn), modalita);
        assert_eq!(pn.get_elenco_sintesi().titolo, "Focus pronto");
        // Un evento delle sessioni a pagina Focus aperta: le righe restano quelle del Focus.
        evento_claude(&p);
        assert_eq!(ids(&pn), modalita);
        assert_eq!(quadro(&pn), ("focus".into(), "Modalità".into()));
        vai(&p, &pn, "agenti");
        assert_eq!(quadro(&pn), ("agenti".into(), "Sessioni".into()));
        assert_eq!(ids(&pn), sessioni);
        assert_eq!(pn.get_elenco_sintesi().titolo, "1 al lavoro", "la testata è di nuovo di Agenti");
        // Il pannello chiuso sulla pagina Focus e riaperto su Agenti (e viceversa).
        vai(&p, &pn, "focus");
        p.pannello_chiuso();
        p.chiedi_vista("agenti");
        p.pannello_aperto(&pn);
        assert_eq!((quadro(&pn), ids(&pn)), (("agenti".into(), "Sessioni".into()), sessioni));
        p.pannello_chiuso();
        p.chiedi_vista("focus");
        p.pannello_aperto(&pn);
        assert_eq!((quadro(&pn), ids(&pn)), (("focus".into(), "Modalità".into()), modalita));
        // Da Focus a Casa: le righe del Focus si tolgono.
        vai(&p, &pn, "casa");
        assert!(ids(&pn).is_empty());
    }

    /// Revisione di G2.5 (1): il Focus spento dalle Impostazioni mentre la sua pagina è aperta
    /// riporta il pannello alla Panoramica, subito: righe tolte, timer fermo, nessuna pagina
    /// aperta. Con un'altra vista aperta il pannello resta dov'è.
    #[test]
    fn focus_spento_a_pagina_aperta_torna_alla_panoramica() {
        let (_s, p, _pillola, _d) = ponte_di_prova();
        let _effetti = p.con_focus(orologio(alle(14, 52)));
        let pn = pannello(&p);
        vai(&p, &pn, "focus");
        p.azione_pagina("focus", AVVIA, "");
        assert!(p.timer_pagina_focus.running());
        p.cambia_modulo_attivo("focus", false);
        assert_eq!(pn.get_vista(), "panoramica");
        assert_eq!(pn.get_elenco_righe().row_count(), 0, "righe del Focus tolte");
        assert!(!p.timer_pagina_focus.running(), "timer fermo");
        assert_eq!(p.pagina_aperta.get(), None);
        // Riacceso, da un'altra vista: spento di nuovo, la vista non cambia.
        p.cambia_modulo_attivo("focus", true);
        vai(&p, &pn, "casa");
        p.cambia_modulo_attivo("focus", false);
        assert_eq!(pn.get_vista(), "casa");
    }

    /// Revisione di G2.5 (2): in corsa «focus.scegli» non cambia la scelta (né quella salvata):
    /// dopo «Ferma» la pagina mostra la modalità di prima.
    #[test]
    fn scegli_in_corsa_non_cambia_la_scelta() {
        let (_s, p, _pillola, _d) = ponte_di_prova();
        let _effetti = p.con_focus(orologio(alle(14, 52)));
        let pn = pannello(&p);
        vai(&p, &pn, "focus");
        p.azione_pagina("focus", AVVIA, "");
        p.azione_pagina("focus", SCEGLI, "studio");
        assert_eq!(p.casa.con_config(|c| focus::scelta_da_config(&c.focus)), Modalita::Lavoro, "la scelta salvata resta Lavoro");
        assert_eq!(pn.get_elenco_fuoco(), 0);
        p.azione_pagina("focus", FERMA, "");
        assert_eq!((pn.get_elenco_fuoco(), valore(&pn)), (0, "50:00".into()), "di nuovo Lavoro");
    }

    /// Revisione di G2.5 (6): fra `set_vista("agenti")` e il `vista-cambiata` differito di Slint la
    /// pagina Focus risulta ancora aperta; un giro del suo timer (o un cambio del Focus) non deve
    /// riscrivere sopra le righe di Agenti.
    #[test]
    fn la_pagina_focus_non_scrive_sopra_agenti() {
        let (_s, p, _pillola, _d) = ponte_di_prova();
        let _effetti = p.con_focus(orologio(alle(14, 52)));
        p.casa.aggiorna_config(|c| c.claude.collegato = true);
        evento_claude(&p);
        let pn = pannello(&p);
        vai(&p, &pn, "focus");
        p.azione_pagina("focus", AVVIA, "");
        p.apri_la_vista_claude();
        assert_eq!(p.pagina_aperta.get(), Some("focus"), "la vista nuova non è ancora arrivata al ponte");
        p.pagina_focus_al_secondo();
        assert_eq!((p.pagina_aperta.get(), p.elenco_righe.row_count()), (Some("focus"), 1), "al giro del timer");
        p.azione_pagina("focus", PAUSA, "");
        let ids: Vec<String> = pn.get_elenco_righe().iter().map(|r| r.id.to_string()).collect();
        assert_eq!((pn.get_elenco_modulo().as_str(), ids), ("agenti", vec![crate::claude::id_sessione("a")]));
        assert!(!p.timer_pagina_focus.running());
    }

    /// D11: «Focus finito» suona (senza toast) quando la corsa finisce, nei due punti in cui il
    /// ponte la chiude col fatto, se la sua regola ha il suono e «Suoni» è acceso. Di serie no;
    /// con «Niente» nessun fatto in pillola e nessun suono.
    #[test]
    fn focus_finito_suona_se_la_regola_lo_dice() {
        let suoni = || crate::sistema::suoni::SUONI_PROVA.with(Cell::get) + crate::sistema::notifiche::SUONI_TOAST_PROVA.with(Cell::get);
        let regole = |p: &Ponte, json: &str| {
            let a: casa_core::config::ConfigAvvisi = serde_json::from_str(json).unwrap();
            p.casa.aggiorna_config(|c| c.avvisi = a);
            p.regole_avvisi_ricalcola();
        };
        let con_suono = r#"{"suoni": true, "regole": {"focus-finito": {"suono": true}}}"#;
        let niente = r#"{"suoni": true, "regole": {"focus-finito": {"suono": true, "dove": "niente"}}}"#;
        // Una corsa avviata e passata, chiusa dalla sveglia o dal controllo da 5 s: i suoni e ciò
        // che la pillola mostra.
        let corsa = |json: Option<&str>, sveglia: bool| -> (usize, Option<Mostra>) {
            let (_s, p, _pillola, _d) = ponte_di_prova();
            if let Some(j) = json {
                regole(&p, j);
            }
            let ora = orologio(alle(14, 52));
            let _effetti = p.con_focus(ora.clone());
            p.azione_modulo("focus", AVVIA);
            avanza(&ora, 51 * MIN);
            let prima = suoni();
            if sveglia {
                p.focus_alla_sveglia(Instant::now());
            } else {
                p.focus_controlla_fine_alle(Instant::now());
            }
            let fatti = suoni() - prima;
            p.aggiorna_umore_a(Instant::now());
            (fatti, mostra(&p))
        };
        let e_fatto = |m: &Option<Mostra>| matches!(m, Some(Mostra::Fatto { id, .. }) if id == "focus");
        for (punto, sveglia) in [("controllo da 5 s", false), ("sveglia", true)] {
            let (n, m) = corsa(Some(con_suono), sveglia);
            assert_eq!(n, 1, "{punto}: col suono");
            assert!(e_fatto(&m), "{punto}: il fatto in pillola {m:?}");
            let (n, m) = corsa(None, sveglia);
            assert_eq!(n, 0, "{punto}: di serie muto");
            assert!(e_fatto(&m), "{punto}: {m:?}");
            let (n, m) = corsa(Some(niente), sveglia);
            assert_eq!(n, 0, "{punto}: «Niente» muto");
            assert!(!e_fatto(&m), "{punto}: «Niente» fuori dalla pillola {m:?}");
        }
    }
}
