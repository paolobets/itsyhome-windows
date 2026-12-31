//! Il giro di benvenuto (H4, spec §5.11): cinque passi in una vista del guscio, dentro il pannello. Qui si
//! decide quando parte, a che passo è e che cosa scrive; la vista (`ui/guscio/benvenuto.slint`) mostra
//! soltanto.
//!
//! **Che cosa scrive.** `benvenuto` nella configurazione, i moduli che l'utente accende o spegne e, solo con
//! «Inizia», l'avvio con Windows. Mai `settings.json` di Claude Code: «Vedi cosa scrivo» apre le Impostazioni,
//! dove la scrittura chiede conferma sull'anteprima.
//!
//! **Con un permesso di Claude** il giro si sospende: il pannello va sul permesso, come dalla pillola
//! (`chiedi_permesso`, o la Coda), e risolto l'ultimo torna al passo di prima. Appena tornato è inerte per
//! `ARMAMENTO_CONSENTI`: il tasto o il clic dato sul permesso non lo manda avanti.
//!
//! **Se il pannello si chiude** (le Impostazioni, la ritirata dal menu) il giro resta al suo passo: riprende alla
//! prossima apertura, o chiuse le Impostazioni. Se isola esce prima della fine resta `da-fare`, e al prossimo
//! avvio si riparte dal saluto.

use super::con_claude::ARMAMENTO_CONSENTI;
use super::{adesso_hh_mm, ponte, scrivi_se_cambia, Ponte};
use crate::attenzione::Fonte;
use crate::claude::PREFISSO_PERMESSO;
use crate::finestra_impostazioni::{apri_al_punto, PUNTO_CLAUDE};
use crate::sistema::scorciatoie::Scorciatoia;
use crate::{BenvenutoUi, Pannello, ScorciatoiaUi};
use casa_core::servizio::CasaService;
use slint::{Model, ModelRc, VecModel};
use std::cell::RefCell;
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// La vista del pannello.
pub const VISTA: &str = "benvenuto";

/// I valori di `Config::benvenuto`; ogni altro vale come mai chiesto.
pub const DA_FARE: &str = "da-fare";
const COMPLETATO: &str = "completato";
const SALTATO: &str = "saltato";

const PASSO_CLAUDE: i32 = 1;
const PASSO_MODULI: i32 = 2;
const PASSO_SCORCIATOIE: i32 = 3;
const ULTIMO_PASSO: i32 = 4;

/// Gli elementi che si premono, come li numera `BersagliBenvenuto` in Slint.
const SALTA: i32 = 0;
const INDIETRO: i32 = 1;
const AVANTI: i32 = 2;
const VEDI: i32 = 3;
const AVVIO: i32 = 9;
/// Da qui gli interruttori dei moduli, nell'ordine in cui si vedono.
const MODULO: i32 = 10;

/// Dove il giro legge e scrive fuori dalla configurazione.
pub struct Mezzi {
    /// Claude Code si collega solo su Windows.
    claude_qui: bool,
    /// Dove sta `settings.json` di Claude Code: si guarda solo se c'è la sua cartella.
    settings: Box<dyn Fn() -> PathBuf>,
    avvio_leggi: Box<dyn Fn() -> Result<bool, String>>,
    avvio_imposta: Box<dyn Fn(bool) -> Result<(), String>>,
    /// Quanto può passare fra i due clic di un doppio clic.
    doppio_clic: Box<dyn Fn() -> Duration>,
    /// Apre il pannello, o lo porta davanti.
    apri: Box<dyn Fn()>,
}

impl Mezzi {
    #[cfg(not(test))]
    fn veri() -> Mezzi {
        use crate::sistema::{autoavvio, servizi};
        Mezzi {
            claude_qui: cfg!(windows),
            settings: Box::new(|| super::con_claude::Contesto::reale().file),
            avvio_leggi: Box::new(|| autoavvio::leggi().map(|s| s.attivo())),
            avvio_imposta: Box::new(autoavvio::imposta),
            doppio_clic: Box::new(crate::sistema::tastiera::doppio_clic),
            // Al giro dopo: chi lo chiede può stare chiudendo una finestra, o tutta isola.
            apri: Box::new(|| slint::Timer::single_shot(Duration::ZERO, servizi::apri)),
        }
    }

    /// Nelle prove niente registro e niente cartelle vere: chi li usa dà i suoi.
    #[cfg(test)]
    fn veri() -> Mezzi {
        Mezzi {
            claude_qui: true,
            settings: Box::new(|| panic!("la prova dia i suoi mezzi")),
            avvio_leggi: Box::new(|| panic!("la prova dia i suoi mezzi")),
            avvio_imposta: Box::new(|_| panic!("la prova dia i suoi mezzi")),
            doppio_clic: Box::new(|| Duration::from_millis(500)),
            apri: Box::new(|| panic!("la prova dia i suoi mezzi")),
        }
    }
}

/// Un giro in corso.
struct Giro {
    passo: i32,
    /// L'interruttore dell'ultimo passo.
    avvio: bool,
    /// Perché l'avvio con Windows non si è potuto cambiare.
    errore: String,
    /// Il permesso (la voce) che si vede al posto del giro.
    sospeso: Option<String>,
    /// La vista è nata su questo passo, già scritta: Narrator non ne annuncia il testo.
    nato: bool,
    /// Prima di qui un clic è il secondo di un doppio clic che ha già cambiato passo.
    clic_dopo: Instant,
    /// Fino a qui i gesti non valgono (`benvenuto_ferma`).
    inerte_fino: Instant,
}

pub struct StatoBenvenuto {
    giro: RefCell<Option<Giro>>,
    mezzi: RefCell<Mezzi>,
    /// Le scorciatoie che non funzionano, con vero se le usa un'altra app. `None`: non si sono registrate.
    non_attive: RefCell<Option<Vec<(Scorciatoia, bool)>>>,
}

impl StatoBenvenuto {
    pub fn nuovo() -> StatoBenvenuto {
        StatoBenvenuto { giro: RefCell::new(None), mezzi: RefCell::new(Mezzi::veri()), non_attive: RefCell::new(None) }
    }
}

/// Se il giro parte da solo a questo avvio. Su un'installazione nuova lo segna da fare, così se isola si chiude
/// a metà riparte. Mai in prova né nella versione in prova dopo un aggiornamento. Con l'import dalla v2 non
/// riuscito aspetta, e resta da fare solo in memoria: scrivere la configurazione impedirebbe di ritentarlo al
/// prossimo avvio. La prima impostazione che si salva porta con sé anche questo.
pub fn all_avvio(casa: &CasaService, nuova: bool, import_riuscito: bool, in_prova: bool, dopo_aggiornamento: bool) -> bool {
    if in_prova || dopo_aggiornamento {
        return false;
    }
    if !import_riuscito {
        if nuova {
            casa.ricorda_config(|c| c.benvenuto = DA_FARE.to_owned());
        }
        return false;
    }
    if nuova {
        casa.aggiorna_config(|c| c.benvenuto = DA_FARE.to_owned());
    }
    casa.con_config(|c| c.benvenuto == DA_FARE)
}

/// Titolo e testo del passo di Claude Code, e se c'è qualcosa da vedere prima di collegarlo.
fn passo_claude(qui: bool, collegato: bool, installato: bool) -> (&'static str, bool) {
    if !qui {
        ("Il collegamento a Claude Code non è disponibile su questo sistema: per ora c'è solo su Windows.", false)
    } else if collegato {
        ("Claude Code è già collegato.", false)
    } else if !installato {
        ("Claude Code non c'è su questo PC: puoi collegarlo dopo dalle Impostazioni.", false)
    } else {
        (
            "Se usi Claude Code, posso dirti quando ha finito o ti chiede un permesso. Aggiungo alcune voci al suo file di impostazioni: prima ti mostro esattamente cosa.",
            true,
        )
    }
}

/// Gli elementi di un passo nell'ordine di Tab, cioè come si leggono: prima il contenuto, poi i pulsanti in basso.
fn ordine(ui: &BenvenutoUi, moduli: usize) -> Vec<i32> {
    let mut v = Vec::new();
    if ui.passo == PASSO_MODULI {
        v.extend((0..moduli as i32).map(|i| MODULO + i));
    }
    if ui.passo == ULTIMO_PASSO {
        v.push(AVVIO);
    } else {
        v.push(SALTA);
    }
    if ui.passo > 0 {
        v.push(INDIETRO);
    }
    if ui.vedi {
        v.push(VEDI);
    }
    v.push(AVANTI);
    v
}

/// Le righe del passo delle scorciatoie, con lo stato vero.
fn scorciatoie(non_attive: Option<&[(Scorciatoia, bool)]>) -> Vec<ScorciatoiaUi> {
    [(Scorciatoia::Apri, "apre il pannello"), (Scorciatoia::Ritirata, "ritira l'isola")]
        .into_iter()
        .map(|(s, che_fa)| {
            let stato = match non_attive.map(|v| v.iter().find(|(x, _)| *x == s)) {
                Some(None) => "attiva",
                Some(Some((_, true))) => "occupata da un'altra app",
                None if cfg!(not(windows)) => "solo su Windows",
                Some(Some((_, false))) | None => "non attiva",
            };
            ScorciatoiaUi { testo: format!("{} {che_fa}", s.tasti()).into(), stato: stato.into(), attiva: stato == "attiva" }
        })
        .collect()
}

/// Le viste in cui si decide un permesso, o si finisce uscendo dal suo dettaglio: da queste, risolto l'ultimo, si
/// torna al giro. Da un'altra no: ci è andato l'utente.
fn mostra_i_permessi(p: &Pannello) -> bool {
    // Nella casella di una sessione l'utente sta scrivendo: non gliela si toglie.
    match p.get_vista().as_str() {
        "agenti" => p.get_elenco_lato() != 2,
        vista => matches!(vista, "coda" | "panoramica"),
    }
}

impl Ponte {
    /// Il giro dal saluto: al primo avvio, dal menu, da Informazioni. Se è già in corso riprende dal suo passo.
    pub fn benvenuto_apri(&self) {
        if !self.benvenuto_in_corso() {
            // La prima volta l'interruttore è una proposta; rifacendo il giro dice com'è adesso.
            let avvio = self.casa.con_config(|c| c.benvenuto == DA_FARE)
                || (self.benvenuto.mezzi.borrow().avvio_leggi)().unwrap_or_else(|_| self.casa.con_config(|c| c.launch_at_login));
            let ora = Instant::now();
            *self.benvenuto.giro.borrow_mut() =
                Some(Giro { passo: 0, avvio, errore: String::new(), sospeso: None, nato: true, clic_dopo: ora, inerte_fino: ora });
        }
        let aperto = self.pannello.borrow().upgrade();
        match aperto {
            Some(p) if !self.benvenuto_si_vede() => match self.permesso_in_attesa(None) {
                Some(voce) => self.benvenuto_sospendi(&p, voce),
                None => self.benvenuto_mostra(&p),
            },
            _ => {}
        }
        // Il pannello si apre, o, se c'è già, torna davanti col fuoco.
        (self.benvenuto.mezzi.borrow().apri)();
    }

    fn benvenuto_in_corso(&self) -> bool {
        self.benvenuto.giro.borrow().is_some()
    }

    fn con_giro<R>(&self, f: impl FnOnce(&mut Giro) -> R) -> Option<R> {
        self.benvenuto.giro.borrow_mut().as_mut().map(f)
    }

    /// Un clic fuori non chiude il pannello: mostra il giro. Con le Impostazioni aperte sì, perché starebbe loro
    /// sopra; il giro torna quando si chiudono.
    pub fn benvenuto_trattiene(&self) -> bool {
        self.benvenuto_si_vede() && self.finestra.borrow().upgrade().is_none()
    }

    /// Il pannello mostra il giro, o il permesso che lo sospende.
    fn benvenuto_si_vede(&self) -> bool {
        let Some(sospeso) = self.con_giro(|g| g.sospeso.is_some()) else { return false };
        self.pannello.borrow().upgrade().is_some_and(|p| p.get_vista() == VISTA || (sospeso && mostra_i_permessi(&p)))
    }

    /// Il permesso in attesa da mostrare: `prima`, se aspetta ancora, o il primo.
    fn permesso_in_attesa(&self, prima: Option<&str>) -> Option<String> {
        let attese = self.attese.borrow();
        let permessi: Vec<String> = attese
            .ordinate()
            .into_iter()
            .filter(|v| v.fonte == Fonte::Claude && v.id.starts_with(PREFISSO_PERMESSO))
            .map(|v| v.id.clone())
            .collect();
        permessi.iter().find(|v| prima == Some(v.as_str())).or(permessi.first()).cloned()
    }

    /// Il pannello appena creato: i gesti del giro. I dati si scrivono solo quando il giro si vede.
    pub(super) fn benvenuto_nel_pannello(&self, p: &Pannello) {
        p.on_benvenuto_premuto(|id| {
            if let Some(ponte) = ponte() {
                ponte.benvenuto_premuto(id, Instant::now());
            }
        });
        p.on_benvenuto_cliccato(|id| {
            if let Some(ponte) = ponte() {
                ponte.benvenuto_cliccato(id, Instant::now());
            }
        });
    }

    /// Il pannello si apre a giro in corso: su un permesso, se ce n'è uno, altrimenti sul giro, qualunque cosa
    /// avesse chiesto la pillola.
    pub(super) fn benvenuto_all_apertura(&self, p: &Pannello) {
        if !self.benvenuto_in_corso() {
            return;
        }
        self.permesso_richiesto.borrow_mut().take();
        self.sessione_richiesta.borrow_mut().take();
        self.claude_casella_chiesta.set(false);
        match self.permesso_in_attesa(None) {
            Some(voce) => {
                if self.permesso_ha_riga(&voce) {
                    self.chiedi_permesso(&voce);
                } else {
                    self.vista_richiesta.set(None);
                    self.apri_nella_coda(p, &voce);
                }
                p.invoke_fuoco_da_tastiera();
                self.con_giro(|g| g.sospeso = Some(voce));
            }
            None => {
                self.con_giro(|g| {
                    g.sospeso = None;
                    g.nato = true;
                });
                self.chiedi_vista(VISTA);
                self.benvenuto_scrivi(p);
            }
        }
    }

    /// Il pannello si chiude: il giro resta al suo passo, e alla prossima apertura si guarda di nuovo se un
    /// permesso aspetta.
    pub(super) fn benvenuto_pannello_chiuso(&self) {
        self.con_giro(|g| g.sospeso = None);
    }

    /// Chiuse le Impostazioni (aperte da «Vedi cosa scrivo», o dalla tray) il giro in corso torna.
    pub(super) fn benvenuto_impostazioni_chiuse(&self) {
        if self.benvenuto_in_corso() {
            (self.benvenuto.mezzi.borrow().apri)();
        }
    }

    /// Le voci in attesa sono cambiate: un permesso sospende il giro, l'ultimo risolto lo riporta.
    pub(super) fn benvenuto_voci_cambiate(&self) {
        let Some(sospeso) = self.con_giro(|g| g.sospeso.clone()) else { return };
        let aperto = self.pannello.borrow().upgrade();
        let Some(p) = aperto else { return };
        let permesso = self.permesso_in_attesa(sospeso.as_deref());
        match (sospeso, permesso) {
            (None, Some(voce)) if p.get_vista() == VISTA => self.benvenuto_sospendi(&p, voce),
            // Risolto quello che si vedeva, un altro aspetta.
            (Some(prima), Some(voce)) if prima != voce && mostra_i_permessi(&p) => self.benvenuto_sospendi(&p, voce),
            (Some(_), None) => {
                self.con_giro(|g| g.sospeso = None);
                if mostra_i_permessi(&p) {
                    self.benvenuto_mostra(&p);
                }
            }
            _ => {}
        }
    }

    /// Il permesso `voce` al posto del giro, col fuoco su «Nega»: nella pagina Agenti sulla riga della sua
    /// sessione, o nella Coda se non ne ha una. «Consenti» si arma da adesso.
    fn benvenuto_sospendi(&self, p: &Pannello, voce: String) {
        if self.permesso_ha_riga(&voce) {
            *self.permesso_richiesto.borrow_mut() = Some(voce.clone());
            if p.get_vista() != "agenti" {
                p.invoke_vai_alla_vista("agenti".into());
            }
            self.vista_cambiata(p);
            self.aggiorna_vista_claude();
        } else {
            self.apri_nella_coda(p, &voce);
            self.vista_cambiata(p);
        }
        p.invoke_fuoco_da_tastiera();
        self.claude_superficie_compare(Instant::now());
        self.con_giro(|g| g.sospeso = Some(voce));
    }

    fn apri_nella_coda(&self, p: &Pannello, voce: &str) {
        let posto = self.attese.borrow().ordinate().iter().position(|v| v.id == voce);
        if let Some(i) = posto {
            p.invoke_apri_coda_su(i as i32);
        }
    }

    /// Il giro nel pannello già aperto, al suo passo, inerte per `ARMAMENTO_CONSENTI`.
    fn benvenuto_mostra(&self, p: &Pannello) {
        self.con_giro(|g| g.nato = true);
        self.benvenuto_ferma(p);
        self.benvenuto_scrivi(p);
        p.invoke_vai_alla_vista(VISTA.into());
        self.vista_cambiata(p);
    }

    /// Per `ARMAMENTO_CONSENTI` i gesti non valgono e i pulsanti si vedono inerti. «Consenti» non c'entra: la sua
    /// guardia non si sposta.
    fn benvenuto_ferma(&self, p: &Pannello) {
        self.con_giro(|g| g.inerte_fino = Instant::now() + ARMAMENTO_CONSENTI);
        p.set_armamenti(p.get_armamenti().wrapping_add(1));
        p.set_benvenuto_fermo(true);
    }

    /// Il passo di adesso nel pannello, col fuoco sul suo pulsante principale.
    fn benvenuto_scrivi(&self, p: &Pannello) {
        let Some(ui) = self.benvenuto_ui() else { return };
        match ui.passo {
            PASSO_MODULI => {
                self.scrivi_interruttori();
                p.set_benvenuto_moduli(ModelRc::from(self.interruttori_moduli.clone()));
            }
            PASSO_SCORCIATOIE => {
                let righe = scorciatoie(self.benvenuto.non_attive.borrow().as_deref());
                p.set_benvenuto_scorciatoie(ModelRc::new(VecModel::from(righe)));
            }
            _ => {}
        }
        let ordine = ordine(&ui, self.interruttori_moduli.row_count());
        // Il pulsante principale: «Vedi cosa scrivo», se c'è, altrimenti quello che va avanti.
        let principale = ordine.iter().position(|e| *e == if ui.vedi { VEDI } else { AVANTI });
        p.set_benvenuto(ui);
        p.set_benvenuto_ordine(ModelRc::new(VecModel::from(ordine)));
        p.set_benvenuto_posto(principale.unwrap_or(0) as i32);
    }

    fn benvenuto_ui(&self) -> Option<BenvenutoUi> {
        let (passo, avvio, errore, nato) = self.con_giro(|g| (g.passo, g.avvio, g.errore.clone(), g.nato))?;
        let ui = |titolo: &str, testo: &str, avanti: &str| BenvenutoUi {
            passo,
            titolo: titolo.into(),
            testo: testo.into(),
            avanti: avanti.into(),
            ..Default::default()
        };
        let mut ui = match passo {
            PASSO_CLAUDE => {
                let mezzi = self.benvenuto.mezzi.borrow();
                let collegato = self.casa.con_config(|c| c.claude.collegato);
                let installato = mezzi.claude_qui && (mezzi.settings)().parent().is_some_and(|c| c.is_dir());
                let (testo, vedi) = passo_claude(mezzi.claude_qui, collegato, installato);
                BenvenutoUi { vedi, ..ui("Collega Claude Code", testo, if vedi { "Più tardi" } else { "Avanti" }) }
            }
            PASSO_MODULI => {
                let google = self.registro.borrow().moduli().iter().any(|m| matches!(m.id, "agenda" | "mail"));
                ui("Moduli", if google { "Agenda e Mail si collegano a Google dalle Impostazioni." } else { "" }, "Avanti")
            }
            PASSO_SCORCIATOIE => ui("Scorciatoie", "", "Avanti"),
            ULTIMO_PASSO => BenvenutoUi {
                avvio: if cfg!(windows) { "Avvia isola con Windows" } else { "Avvia isola con il sistema" }.into(),
                avvio_acceso: avvio,
                errore: errore.into(),
                ..ui("Fatto. Clicca la pillola quando vuoi.", "", "Inizia")
            },
            _ => ui("Ciao, sono isola.", "Sto qui in alto: ti dico cosa succede sul PC e cosa ti aspetta, senza disturbarti.", "Comincia"),
        };
        if nato {
            let detti: Vec<&str> = [&ui.titolo, &ui.testo, &ui.errore].into_iter().map(|t| t.as_str()).filter(|t| !t.is_empty()).collect();
            ui.descrizione = detti.join(" ").into();
        }
        Some(ui)
    }

    /// Un clic nel giro. Dopo uno che ha cambiato passo, il secondo di un doppio clic non vale: cadrebbe su un
    /// pulsante appena nato, di un passo non letto.
    fn benvenuto_cliccato(&self, id: i32, ora: Instant) {
        let Some(prima) = self.con_giro(|g| (ora >= g.clic_dopo).then_some(g.passo)).flatten() else { return };
        self.benvenuto_premuto(id, ora);
        let doppio_clic = (self.benvenuto.mezzi.borrow().doppio_clic)();
        self.con_giro(|g| {
            if g.passo != prima {
                g.clic_dopo = ora + doppio_clic;
            }
        });
    }

    /// Un gesto nel giro. Sospeso, o fermo, non vale.
    fn benvenuto_premuto(&self, id: i32, ora: Instant) {
        let vale = |g: &mut Giro| (g.sospeso.is_none() && ora >= g.inerte_fino).then_some(g.passo);
        let Some(passo) = self.con_giro(vale).flatten() else { return };
        let aperto = self.pannello.borrow().upgrade();
        if let Some(p) = aperto {
            p.set_benvenuto_fermo(false);
        }
        match (id, passo) {
            (SALTA, _) => self.benvenuto_finisci(SALTATO),
            (INDIETRO, 1..) => self.benvenuto_vai(passo - 1),
            (AVANTI, ULTIMO_PASSO) => self.benvenuto_inizia(),
            (AVANTI, _) => self.benvenuto_vai(passo + 1),
            (VEDI, PASSO_CLAUDE) if self.benvenuto_ui().is_some_and(|ui| ui.vedi) => apri_al_punto(PUNTO_CLAUDE, || self.chiedi_impostazioni()),
            (AVVIO, ULTIMO_PASSO) => {
                self.con_giro(|g| {
                    g.avvio = !g.avvio;
                    g.errore.clear();
                });
                self.benvenuto_aggiorna();
            }
            (MODULO.., PASSO_MODULI) => {
                if let Some(m) = self.interruttori_moduli.row_data((id - MODULO) as usize) {
                    self.cambia_modulo_attivo(&m.id, !m.acceso);
                }
            }
            _ => {}
        }
    }

    fn benvenuto_vai(&self, passo: i32) {
        self.con_giro(|g| {
            g.passo = passo;
            g.nato = false;
        });
        let aperto = self.pannello.borrow().upgrade();
        if let Some(p) = aperto {
            // «Inizia» nasce dov'era «Avanti»: un doppio clic non deve consentire l'avvio con Windows.
            if passo == ULTIMO_PASSO {
                self.benvenuto_ferma(&p);
            }
            self.benvenuto_scrivi(&p);
        }
    }

    /// Lo stesso passo, cambiato: il fuoco resta dov'è.
    fn benvenuto_aggiorna(&self) {
        let aperto = self.pannello.borrow().upgrade();
        if let (Some(p), Some(ui)) = (aperto, self.benvenuto_ui()) {
            scrivi_se_cambia(p.get_benvenuto(), ui, |ui| p.set_benvenuto(ui));
        }
    }

    /// «Inizia»: l'unico punto in cui il giro cambia l'avvio con Windows, e solo se non è già così. Se non ci
    /// riesce lo dice e resta lì; un altro «Inizia» finisce comunque.
    fn benvenuto_inizia(&self) {
        let Some((vuole, gia_detto)) = self.con_giro(|g| (g.avvio, !g.errore.is_empty())) else { return };
        if !gia_detto && (self.benvenuto.mezzi.borrow().avvio_leggi)() != Ok(vuole) {
            let esito = (self.benvenuto.mezzi.borrow().avvio_imposta)(vuole);
            if let Err(e) = esito {
                eprintln!("{e}");
                *self.errore_config.borrow_mut() = Some(format!("{} · {e}", adesso_hh_mm()));
                self.con_giro(|g| {
                    g.avvio = !vuole;
                    g.nato = false;
                    g.errore = "Non è stato possibile cambiarlo. Puoi riprovare dalle Impostazioni.".to_owned();
                });
                self.benvenuto_aggiorna();
                return;
            }
            self.casa.aggiorna_config(|c| c.launch_at_login = vuole);
        }
        self.benvenuto_finisci(COMPLETATO);
    }

    /// Il giro è finito: si ricorda come, e il pannello lascia il posto alla pillola. Un giro completato e poi
    /// rifatto e saltato resta completato.
    fn benvenuto_finisci(&self, come: &str) {
        self.benvenuto.giro.borrow_mut().take();
        if self.casa.con_config(|c| c.benvenuto != come && c.benvenuto != COMPLETATO) {
            self.casa.aggiorna_config(|c| c.benvenuto = come.to_owned());
        }
        if let Some(chiudi) = self.chiudi_pannello.borrow().as_ref() {
            chiudi();
        }
    }

    /// Com'è andata la registrazione delle scorciatoie.
    #[cfg(any(windows, test))]
    pub fn benvenuto_scorciatoie(&self, non_attive: Vec<(Scorciatoia, bool)>) {
        *self.benvenuto.non_attive.borrow_mut() = Some(non_attive);
    }
}

#[cfg(test)]
pub(crate) mod test {
    use super::*;
    use crate::ponte::test::{ponte_di_prova, ponte_su, Spegni};
    use crate::test_ui::{etichetta_col_fuoco, tasto};
    use claude_hook::Decisione;
    use i_slint_backend_testing::{mock_elapsed_time, AccessibleRole, ElementHandle};
    use slint::platform::{Key, WindowEvent};
    use slint::ComponentHandle;
    use std::cell::Cell;
    use std::rc::Rc;
    use std::sync::mpsc::TryRecvError;

    /// Ciò che il giro ha fatto fuori dal pannello, coi mezzi finti.
    pub struct Banco {
        pub ponte: Rc<Ponte>,
        /// Ogni scrittura dell'avvio con Windows.
        scritture: Rc<RefCell<Vec<bool>>>,
        /// Com'è l'avvio con Windows; `Err`: Windows rifiuta.
        avvio: Rc<RefCell<Result<bool, String>>>,
        aperture: Rc<Cell<u32>>,
        chiusure: Rc<Cell<u32>>,
        impostazioni: Rc<Cell<u32>>,
        settings: PathBuf,
        _cartelle: [tempfile::TempDir; 2],
        _pillola: crate::Pillola,
        _spegni: Spegni,
    }

    /// I byte di `settings.json` nelle prove.
    const SETTINGS: &[u8] = b"{\r\n  \"model\": \"opus\",\r\n  \"hooks\": {}\r\n}";

    /// Un ponte con Claude Code installato e non collegato.
    pub fn banco() -> Banco {
        let (_spegni, ponte, _pillola, cartella) = ponte_di_prova();
        let casa = tempfile::tempdir().unwrap();
        let settings = casa.path().join(".claude").join("settings.json");
        std::fs::create_dir(settings.parent().unwrap()).unwrap();
        std::fs::write(&settings, SETTINGS).unwrap();
        let b = Banco {
            ponte,
            scritture: Rc::default(),
            avvio: Rc::new(RefCell::new(Ok(false))),
            aperture: Rc::default(),
            chiusure: Rc::default(),
            impostazioni: Rc::default(),
            settings,
            _cartelle: [cartella, casa],
            _pillola,
            _spegni,
        };
        let file = b.settings.clone();
        let (letto, avvio, scritture, aperture) = (b.avvio.clone(), b.avvio.clone(), b.scritture.clone(), b.aperture.clone());
        *b.ponte.benvenuto.mezzi.borrow_mut() = Mezzi {
            claude_qui: true,
            settings: Box::new(move || file.clone()),
            avvio_leggi: Box::new(move || letto.borrow().clone()),
            avvio_imposta: Box::new(move |si| {
                scritture.borrow_mut().push(si);
                let mut a = avvio.borrow_mut();
                if a.is_ok() {
                    *a = Ok(si);
                }
                a.clone().map(|_| ())
            }),
            doppio_clic: Box::new(|| Duration::from_millis(500)),
            apri: Box::new(move || aperture.set(aperture.get() + 1)),
        };
        let (chiusure, impostazioni) = (b.chiusure.clone(), b.impostazioni.clone());
        b.ponte.su_chiudi_pannello(move || chiusure.set(chiusure.get() + 1));
        b.ponte.su_apri_impostazioni(move || impostazioni.set(impostazioni.get() + 1));
        b
    }

    impl Banco {
        /// La prima volta su un'installazione nuova.
        pub fn nuova(&self) {
            assert!(all_avvio(self.ponte.casa(), true, true, false, false), "il giro parte da solo");
            self.ponte.benvenuto_apri();
        }

        /// Un pannello aperto come lo apre `Apertura`, con la tastiera pronta.
        pub fn pannello(&self) -> Pannello {
            let p = Pannello::new().unwrap();
            self.ponte.riempi(&p);
            p.on_alt_premuto(|| false);
            p.on_carattere_stampabile(|t| t.chars().all(|c| !c.is_control() && c != ' ' && (c as u32) < 0xE000));
            let (ponte, debole) = (self.ponte.clone(), p.as_weak());
            p.on_vista_cambiata(move || ponte.vista_cambiata(&debole.upgrade().unwrap()));
            p.show().unwrap();
            p.set_aperto(true);
            p.window().dispatch_event(WindowEvent::WindowActiveChanged(true));
            self.ponte.pannello_aperto(&p);
            passa(1000);
            p
        }

        /// `volte` pressioni di «Avanti», come le manda la vista.
        pub fn avanti(&self, volte: i32) {
            (0..volte).for_each(|_| self.premi(AVANTI));
        }

        /// Windows rifiuta di cambiare l'avvio.
        pub fn avvio_rifiutato(&self) {
            *self.avvio.borrow_mut() = Err("rifiutato".into());
        }

        /// Al passo dei moduli i primi `n` di sei, uguali su ogni sistema: i quattro veri e due che verranno. Vanno
        /// rimesse dopo ogni `scrivi_interruttori` (un passo scritto, un ritorno da un permesso, un interruttore).
        pub fn righe(&self, p: &Pannello, n: usize) {
            let voci = [
                ("focus", "Focus", "Timer e modalità per concentrarti."),
                ("musica", "Musica", "Cosa suona sul PC, nella Panoramica e nella pillola."),
                ("agenda", "Agenda", "Il prossimo impegno di Google Calendar, nella Panoramica e nella pillola."),
                ("mail", "Mail", "Quante mail hai da leggere in Gmail, nella Panoramica."),
                ("documenti", "Documenti", "Crea e rivedi documenti con Claude."),
                ("disco", "Disco", "Tiene in ordine il PC e libera spazio."),
            ]
            .map(|(id, nome, descrizione)| crate::InterruttoreModuloUi { id: id.into(), nome: nome.into(), descrizione: descrizione.into(), acceso: id != "disco" });
            let veri: Vec<_> = self.ponte.interruttori_moduli.iter().collect();
            assert!(veri.iter().all(|m| voci.contains(m)), "le righe a mano sono quelle vere: {veri:?}");
            self.ponte.interruttori_moduli.set_vec(voci[..n].to_vec());
            let ui = BenvenutoUi { testo: "Agenda e Mail si collegano a Google dalle Impostazioni.".into(), ..p.get_benvenuto() };
            let ordine = ordine(&ui, n);
            p.set_benvenuto_posto(ordine.len() as i32 - 1);
            p.set_benvenuto_ordine(ModelRc::new(VecModel::from(ordine)));
            p.set_benvenuto(ui);
            passa(50);
        }

        /// Un gesto fatto con calma, dopo ogni inerzia.
        fn premi(&self, id: i32) {
            self.ponte.benvenuto_premuto(id, Instant::now() + ARMAMENTO_CONSENTI);
        }

        fn passo(&self) -> Option<i32> {
            self.ponte.con_giro(|g| g.passo)
        }

        fn salvato(&self) -> String {
            self.ponte.casa().config().benvenuto
        }

        /// Come se fossero passati i 600 ms dal ritorno del giro, per la guardia di Rust e per l'aspetto, e il tempo
        /// del doppio clic.
        pub fn passata_l_inerzia(&self) {
            self.ponte.con_giro(|g| (g.inerte_fino, g.clic_dopo) = (Instant::now(), Instant::now()));
            passa(700);
        }

        pub fn mezzi(&self, cambia: impl FnOnce(&mut Mezzi)) {
            cambia(&mut self.ponte.benvenuto.mezzi.borrow_mut());
        }
    }

    pub fn passa(ms: u64) {
        slint::platform::update_timers_and_animations();
        mock_elapsed_time(Duration::from_millis(ms));
        slint::platform::update_timers_and_animations();
    }

    pub fn senza_claude(m: &mut Mezzi) {
        m.settings = Box::new(|| PathBuf::from("cartella-che-manca").join(".claude").join("settings.json"));
    }

    fn c_e(p: &Pannello, nome: &str) -> bool {
        ElementHandle::find_by_accessible_label(p, nome).next().is_some()
    }

    /// Un tasto tenuto premuto.
    fn ripetuto(p: &Pannello, tasto: Key) {
        p.window().dispatch_event(WindowEvent::KeyPressed { text: tasto.into() });
        for _ in 0..3 {
            p.window().dispatch_event(WindowEvent::KeyPressRepeated { text: tasto.into() });
        }
        p.window().dispatch_event(WindowEvent::KeyReleased { text: tasto.into() });
    }

    /// D17: mai in prova, né nella versione in prova dopo un aggiornamento, né con una configurazione che c'è
    /// già; e finché l'import dalla v2 non riesce non si scrive niente, perché si possa ritentare.
    #[test]
    fn mai_in_prova() {
        let parte = |config: &str, nuova, import_riuscito, in_prova, dopo_aggiornamento| {
            let (_s, ponte, _pl, _d) = ponte_di_prova();
            ponte.casa().aggiorna_config(|c| c.benvenuto = config.to_owned());
            let si = all_avvio(ponte.casa(), nuova, import_riuscito, in_prova, dopo_aggiornamento);
            (si, ponte.casa().config().benvenuto)
        };
        assert_eq!(parte("", true, true, false, false), (true, DA_FARE.to_owned()));
        for (import_riuscito, in_prova, dopo) in [(true, true, false), (true, false, true), (false, false, false)] {
            // Con l'import non riuscito resta da fare, ma in memoria.
            let resta = if import_riuscito { "" } else { DA_FARE };
            assert_eq!(parte("", true, import_riuscito, in_prova, dopo), (false, resta.to_owned()));
            assert_eq!(parte(DA_FARE, false, import_riuscito, in_prova, dopo), (false, DA_FARE.to_owned()));
        }
        for config in ["", COMPLETATO, SALTATO, "chissà"] {
            assert_eq!(parte(config, false, true, false, false), (false, config.to_owned()), "configurazione già presente");
        }
    }

    /// D17: chiusa a metà, isola riparte dal saluto; finito il giro, non più.
    #[test]
    fn chiusa_a_meta_riparte() {
        let b = banco();
        b.nuova();
        assert_eq!((b.passo(), b.aperture.get()), (Some(0), 1));
        b.avanti(3);
        assert_eq!((b.passo(), b.salvato()), (Some(3), DA_FARE.to_owned()));
        // Un altro avvio, sulla stessa configurazione.
        let config = tempfile::tempdir().unwrap();
        std::fs::write(config.path().join("assistente.json"), serde_json::to_string(&b.ponte.casa().config()).unwrap()).unwrap();
        drop(b);
        let (_s, ponte, _pl, _a) = ponte_su(config.path());
        assert!(all_avvio(ponte.casa(), false, true, false, false));
        ponte.benvenuto.mezzi.borrow_mut().apri = Box::new(|| {});
        ponte.benvenuto_apri();
        assert_eq!(ponte.con_giro(|g| g.passo), Some(0));
        ponte.benvenuto_premuto(SALTA, Instant::now());
        assert!(!all_avvio(ponte.casa(), false, true, false, false));
    }

    #[test]
    fn salta_e_completa_si_ricordano() {
        for passo in 0..=ULTIMO_PASSO {
            let b = banco();
            b.nuova();
            b.avanti(passo);
            b.premi(SALTA);
            assert_eq!((b.salvato().as_str(), b.passo(), b.chiusure.get()), (SALTATO, None, 1), "{passo}");
            // Un secondo gesto arrivato prima che il pannello si chiuda non fa niente.
            b.premi(AVANTI);
            assert_eq!((b.passo(), b.chiusure.get()), (None, 1));
        }
        let b = banco();
        b.nuova();
        b.avanti(ULTIMO_PASSO + 1);
        assert_eq!((b.salvato().as_str(), b.passo(), b.chiusure.get()), (COMPLETATO, None, 1));
        // Rifatto e saltato: era già completato.
        b.ponte.benvenuto_apri();
        assert_eq!(b.passo(), Some(0));
        b.premi(SALTA);
        assert_eq!(b.salvato(), COMPLETATO);
    }

    /// La minaccia unica del giro (§5.11): in nessun modo scrive `settings.json`, né accanto.
    #[test]
    fn il_giro_non_scrive_settings() {
        let b = banco();
        let cartella = b.settings.parent().unwrap().to_owned();
        let intatto = |quando: &str| {
            assert_eq!(std::fs::read(&b.settings).unwrap(), SETTINGS, "{quando}");
            assert_eq!(std::fs::read_dir(&cartella).unwrap().count(), 1, "{quando}: un file in più");
            assert!(!b.ponte.casa().config().claude.collegato && b.ponte.claude_preparato.borrow().is_none(), "{quando}");
        };
        b.nuova();
        b.avanti(1);
        crate::finestra_impostazioni::punto_in_attesa();
        b.premi(VEDI);
        assert_eq!(b.impostazioni.get(), 1);
        assert_eq!(crate::finestra_impostazioni::punto_in_attesa(), Some(PUNTO_CLAUDE), "l'anteprima di sempre");
        assert_eq!(b.passo(), Some(PASSO_CLAUDE), "il giro resta lì");
        intatto("Vedi cosa scrivo");
        b.avanti(ULTIMO_PASSO);
        assert_eq!(b.salvato(), COMPLETATO, "fino in fondo");
        intatto("tutti i passi");
        for passo in 0..=ULTIMO_PASSO {
            b.ponte.benvenuto_apri();
            b.avanti(passo);
            b.premi(SALTA);
            intatto("Salta");
        }
    }

    #[test]
    fn senza_claude_lo_dice() {
        let b = banco();
        b.nuova();
        b.avanti(1);
        let ui = || b.ponte.benvenuto_ui().unwrap();
        assert!(ui().testo.starts_with("Se usi Claude Code, posso dirti") && ui().vedi && ui().avanti == "Più tardi");
        b.mezzi(senza_claude);
        assert_eq!(ui().testo, "Claude Code non c'è su questo PC: puoi collegarlo dopo dalle Impostazioni.");
        assert!(!ui().vedi && ui().avanti == "Avanti");
        b.ponte.casa().aggiorna_config(|c| c.claude.collegato = true);
        assert_eq!((ui().testo.as_str(), ui().vedi), ("Claude Code è già collegato.", false));
        b.mezzi(|m| m.claude_qui = false);
        assert!(ui().testo.contains("non è disponibile su questo sistema") && !ui().vedi);
        // Dove non c'è niente da vedere il gesto non apre niente.
        b.premi(VEDI);
        assert_eq!((b.impostazioni.get(), b.passo()), (0, Some(PASSO_CLAUDE)));
    }

    /// Gli interruttori veri dei moduli che si spengono qui, con effetto subito.
    #[test]
    fn moduli_del_passo_3() {
        let b = banco();
        b.nuova();
        b.avanti(PASSO_MODULI);
        let p = b.pannello();
        let nomi: Vec<String> = p.get_benvenuto_moduli().iter().map(|m| m.nome.to_string()).collect();
        assert_eq!(nomi, if cfg!(windows) { vec!["Focus", "Musica", "Agenda", "Mail", "Disco"] } else { vec!["Focus"] });
        assert_eq!(p.get_benvenuto().testo.contains("si collegano a Google dalle Impostazioni"), cfg!(windows));
        let interruttore = || {
            let quello = |e: &ElementHandle| e.accessible_role() == Some(AccessibleRole::Switch);
            ElementHandle::find_by_accessible_label(&p, "Focus").find(quello).expect("l'interruttore")
        };
        assert_eq!(interruttore().accessible_checked(), Some(true));
        for acceso in [false, true] {
            interruttore().invoke_accessible_default_action();
            passa(20);
            let c = b.ponte.casa().config();
            assert_eq!(c.moduli.iter().find(|m| m.id == "focus").map(|m| m.attivo), Some(acceso), "salvato subito");
            assert_eq!(b.ponte.registro.borrow().ordine_id().contains(&"focus"), acceso, "e fatto subito");
            assert_eq!(interruttore().accessible_checked(), Some(acceso));
        }
        assert_eq!(b.passo(), Some(PASSO_MODULI));
    }

    /// Le scorciatoie dicono com'è andata davvero la registrazione.
    #[test]
    fn stato_delle_scorciatoie() {
        let stati = |non_attive: Option<&[(Scorciatoia, bool)]>| -> Vec<(String, String, bool)> {
            scorciatoie(non_attive).into_iter().map(|s| (s.testo.into(), s.stato.into(), s.attiva)).collect()
        };
        let (apri, ritira) = ("Ctrl+Alt+Maiusc+Spazio apre il pannello".to_owned(), "Ctrl+Alt+Maiusc+I ritira l'isola".to_owned());
        assert_eq!(stati(Some(&[])), [(apri.clone(), "attiva".to_owned(), true), (ritira.clone(), "attiva".to_owned(), true)]);
        assert_eq!(
            stati(Some(&[(Scorciatoia::Apri, false), (Scorciatoia::Ritirata, true)])),
            [(apri, "non attiva".to_owned(), false), (ritira, "occupata da un'altra app".to_owned(), false)]
        );
        assert!(stati(None).iter().all(|s| !s.2), "non registrate");
        let b = banco();
        b.ponte.benvenuto_scorciatoie(vec![(Scorciatoia::Apri, true)]);
        b.nuova();
        b.avanti(PASSO_SCORCIATOIE);
        let p = b.pannello();
        assert_eq!(p.get_benvenuto_scorciatoie().iter().map(|s| s.attiva).collect::<Vec<_>>(), [false, true]);
    }

    /// Il consenso è «Inizia»: né l'interruttore, né «Salta», né Esc toccano l'avvio con Windows.
    #[test]
    fn avvio_con_windows_solo_con_inizia() {
        let b = banco();
        b.nuova();
        b.avanti(ULTIMO_PASSO);
        let p = b.pannello();
        assert!(p.get_benvenuto().avvio_acceso, "la prima volta è acceso");
        b.premi(AVVIO);
        b.premi(AVVIO);
        assert!(p.get_benvenuto().avvio_acceso);
        tasto(&p, Key::Escape);
        assert_eq!((b.salvato().as_str(), b.scritture.borrow().len()), (SALTATO, 0), "Esc salta e non scrive");
        assert!(!b.ponte.casa().config().launch_at_login);
        for passo in 0..=ULTIMO_PASSO {
            b.ponte.benvenuto_apri();
            b.avanti(passo);
            b.premi(SALTA);
        }
        assert!(b.scritture.borrow().is_empty(), "«Salta» da ogni passo");

        let b = banco();
        b.nuova();
        b.avanti(ULTIMO_PASSO);
        assert!(b.scritture.borrow().is_empty());
        b.avanti(1);
        assert_eq!(*b.scritture.borrow(), [true]);
        assert!(b.ponte.casa().config().launch_at_login);
        // Rifatto: com'è davvero; non cambiato non si riscrive, spento si spegne.
        let rifai = |b: &Banco| {
            b.ponte.benvenuto_apri();
            b.avanti(ULTIMO_PASSO);
            b.ponte.benvenuto_ui().unwrap().avvio_acceso
        };
        assert!(rifai(&b));
        b.avanti(1);
        assert_eq!(b.scritture.borrow().len(), 1);
        rifai(&b);
        b.premi(AVVIO);
        b.avanti(1);
        assert_eq!(*b.scritture.borrow(), [true, false]);
        assert!(!b.ponte.casa().config().launch_at_login && !rifai(&b));
    }

    /// «Inizia» nasce dov'era «Avanti»: il secondo clic di un doppio clic non consente l'avvio con Windows.
    #[test]
    fn doppio_clic_su_avanti_non_inizia() {
        let b = banco();
        b.nuova();
        b.avanti(ULTIMO_PASSO - 1);
        let p = b.pannello();
        for _ in 0..2 {
            b.ponte.benvenuto_premuto(AVANTI, Instant::now());
        }
        assert_eq!((b.passo(), b.scritture.borrow().len()), (Some(ULTIMO_PASSO), 0));
        passa(20);
        assert!(p.get_benvenuto_inerte(), "e si vede");
        b.passata_l_inerzia();
        b.ponte.benvenuto_premuto(AVANTI, Instant::now());
        assert_eq!((b.passo(), b.scritture.borrow().len()), (None, 1));
    }

    /// Windows rifiuta: lo si dice, l'interruttore torna com'era e il giro si può finire.
    #[test]
    fn avvio_con_windows_rifiutato() {
        let b = banco();
        b.avvio_rifiutato();
        b.nuova();
        b.avanti(ULTIMO_PASSO + 1);
        let ui = b.ponte.benvenuto_ui().expect("ancora qui");
        assert!(!ui.avvio_acceso && ui.errore.contains("Impostazioni"));
        assert!(!b.ponte.casa().config().launch_at_login);
        b.avanti(1);
        assert_eq!((b.salvato().as_str(), b.scritture.borrow().len()), (COMPLETATO, 1));
    }

    /// §1.6: in ogni passo un permesso prende il posto del giro, col fuoco su «Nega». Un Invio dato in quell'istante,
    /// anche tenuto premuto, non consente e non manda avanti il giro; deciso, si torna allo stesso passo, e anche lì
    /// un Invio o un Esc di troppo non valgono.
    #[test]
    fn permesso_passa_sul_benvenuto() {
        for passo in 0..=ULTIMO_PASSO {
            let b = banco();
            // Senza la pagina Agenti collegata il permesso non ha una riga, e si vede nella Coda.
            let con_la_riga = passo % 2 == 0;
            b.ponte.casa().aggiorna_config(|c| c.claude.collegato = con_la_riga);
            b.nuova();
            b.avanti(passo);
            let p = b.pannello();
            assert_eq!(p.get_vista(), VISTA);
            let principale = etichetta_col_fuoco(&p);
            let rx = b.ponte.permesso_di_prova(1, "s1", 10);
            // Subito, prima che l'interfaccia abbia girato.
            ripetuto(&p, Key::Return);
            passa(300);
            assert_eq!(p.get_vista(), if con_la_riga { "agenti" } else { "coda" }, "{passo}");
            assert_eq!(etichetta_col_fuoco(&p), "Nega", "{passo}");
            ripetuto(&p, Key::Return);
            p.window().dispatch_event(WindowEvent::KeyPressed { text: Key::Control.into() });
            tasto(&p, Key::Return);
            p.window().dispatch_event(WindowEvent::KeyReleased { text: Key::Control.into() });
            assert_eq!(rx.try_recv(), Err(TryRecvError::Empty), "{passo}: armato");
            assert_eq!(b.passo(), Some(passo));
            assert!(b.ponte.benvenuto_trattiene(), "un clic fuori non chiude");
            // Passato l'armamento, «Nega» nega.
            passa(700);
            b.ponte.arma_di_prova();
            tasto(&p, Key::Return);
            assert_eq!(rx.try_recv(), Ok(Decisione::Nega), "{passo}");
            ripetuto(&p, Key::Return);
            tasto(&p, Key::Escape);
            passa(300);
            assert_eq!((p.get_vista().as_str(), b.passo()), (VISTA, Some(passo)), "di nuovo il giro");
            assert_eq!(etichetta_col_fuoco(&p), principale, "{passo}");
            assert!(p.get_benvenuto_inerte(), "{passo}: e lo mostra");
            tasto(&p, Key::Return);
            tasto(&p, Key::Escape);
            assert_eq!((b.passo(), b.impostazioni.get()), (Some(passo), 0), "{passo}: appena tornato è inerte");
            b.passata_l_inerzia();
            assert!(!p.get_benvenuto_inerte());
            tasto(&p, Key::Escape);
            assert_eq!(b.passo(), None, "{passo}: poi no");
        }
    }

    /// Spazio tenuto giù su «Avanti» mentre arriva un permesso: le ripetizioni non lo negano, nemmeno passato
    /// l'armamento. Lasciato e premuto di nuovo, sì.
    #[test]
    fn spazio_tenuto_non_risponde_al_permesso() {
        for con_la_riga in [true, false] {
            let b = banco();
            b.ponte.casa().aggiorna_config(|c| c.claude.collegato = con_la_riga);
            b.nuova();
            b.avanti(2);
            let p = b.pannello();
            let spazio = || Key::Space.into();
            p.window().dispatch_event(WindowEvent::KeyPressed { text: spazio() });
            assert_eq!(b.passo(), Some(3));
            let rx = b.ponte.permesso_di_prova(1, "s1", 10);
            passa(700);
            b.ponte.arma_di_prova();
            assert_eq!(etichetta_col_fuoco(&p), "Nega");
            for _ in 0..3 {
                p.window().dispatch_event(WindowEvent::KeyPressRepeated { text: spazio() });
                passa(30);
            }
            assert_eq!(rx.try_recv(), Err(TryRecvError::Empty), "nessuno ha risposto");
            p.window().dispatch_event(WindowEvent::KeyReleased { text: spazio() });
            tasto(&p, Key::Space);
            assert_eq!(rx.try_recv(), Ok(Decisione::Nega), "una pressione nuova vale");
        }
    }

    /// Un avvio di isola su questa cartella con questa v2: l'errore dell'import, e se il giro parte. Non è tutto
    /// `main`: ci sono l'import, il ponte, il giro, l'avvio con Windows (che qui il registro dà acceso: lo lascia
    /// una v3 di prima) e il Focus; poi si aprono le Impostazioni. In `main` il ponte nasce dopo il giro e l'avvio
    /// con Windows. Mancano i servizi, Google, la chiave API e gli avvisi delle cuffie e della spesa.
    fn avvio_su(dir: &std::path::Path, v2: &str) -> (Option<String>, bool, Spegni, Rc<Ponte>) {
        let v2 = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../casa-core/tests/fixture").join(v2);
        let nuova = crate::avvio::installazione_nuova(dir);
        let errore = crate::avvio::importa_se_serve(dir, Some(&v2), &casa_core::segreti::MemoriaSegreti::new());
        let (spegni, ponte, _pillola, _arrivati) = ponte_su(dir);
        let parte = all_avvio(ponte.casa(), nuova, errore.is_none(), false, false);
        use crate::sistema::autoavvio::{test::FINTO, Stato};
        FINTO.set(Some(Stato::Acceso { percorso_giusto: true }));
        crate::sincronizza_avvio(ponte.casa());
        ponte.avvia_focus();
        assert!(!ponte.moduli_vivi.borrow().is_empty(), "il Focus");
        assert!(ponte.casa().config().launch_at_login);
        // Intanto spento da Gestione attività.
        FINTO.set(Some(Stato::DisattivatoDaWindows));
        let f = crate::FinestraImpostazioni::new().unwrap();
        ponte.collega_finestra(&f);
        assert!(!f.get_avvio_con_sistema(), "le Impostazioni dicono com'è");
        ponte.finestra_chiusa();
        FINTO.set(None);
        (errore, parte, spegni, ponte)
    }

    /// Import dalla v2 non riuscito: il giro aspetta e non scrive niente, così l'import si ritenta; la prima
    /// impostazione cambiata dall'utente salva anche che è da fare.
    #[test]
    fn import_fallito_e_poi_un_impostazione_cambiata() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("assistente.json");
        let (errore, parte, spegni, ponte) = avvio_su(dir.path(), "v2-corrotta.json");
        assert!(errore.is_some() && !parte);
        drop((spegni, ponte));
        assert!(!file.exists(), "l'import si può ritentare");

        let (_, parte, spegni, ponte) = avvio_su(dir.path(), "v2-corrotta.json");
        assert!(!parte);
        ponte.casa().aggiorna_config(|c| c.volume_rotella = false);
        drop((spegni, ponte));
        assert!(file.exists());
        let (_, parte, _spegni, ponte) = avvio_su(dir.path(), "v2-corrotta.json");
        assert!(parte && !ponte.casa().config().volume_rotella, "al prossimo avvio il giro parte");
    }

    /// Chi apre isola con una v2 che non si legge e non tocca niente ritrova le sue impostazioni appena la v2 si
    /// legge: l'avvio intero, e aprire le Impostazioni, non fanno nascere il file.
    #[test]
    fn import_fallito_e_poi_riuscito() {
        let dir = tempfile::tempdir().unwrap();
        for _ in 0..2 {
            let (errore, parte, spegni, ponte) = avvio_su(dir.path(), "v2-corrotta.json");
            assert!(errore.is_some() && !parte);
            drop((spegni, ponte));
            assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0, "niente di scritto");
        }
        let (errore, parte, _spegni, ponte) = avvio_su(dir.path(), "v2-completa.json");
        assert!(errore.is_none() && parte && ponte.casa().config().importata_da_v2);
    }

    /// Lo stesso se l'import riesce ma non si salva (qui il posto del file provvisorio è occupato).
    #[test]
    fn import_non_salvato_e_poi_ritentato() {
        let dir = tempfile::tempdir().unwrap();
        let provvisorio = dir.path().join("assistente.json.tmp");
        std::fs::create_dir(&provvisorio).unwrap();
        let (errore, parte, spegni, ponte) = avvio_su(dir.path(), "v2-completa.json");
        assert!(errore.is_some() && !parte);
        assert_eq!(ponte.casa().config().benvenuto, DA_FARE, "in memoria");
        drop((spegni, ponte));
        std::fs::remove_dir(&provvisorio).unwrap();
        let (errore, parte, _spegni, ponte) = avvio_su(dir.path(), "v2-completa.json");
        assert!(errore.is_none() && parte && ponte.casa().config().importata_da_v2);
    }

    /// Import riuscito e isola interrotta subito dopo, prima di ogni altra riga: il giro non si perde.
    #[test]
    fn import_riuscito_e_interruzione_subito_dopo() {
        let dir = tempfile::tempdir().unwrap();
        let v2 = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../casa-core/tests/fixture/v2-completa.json");
        assert_eq!(crate::avvio::importa_se_serve(dir.path(), Some(&v2), &casa_core::segreti::MemoriaSegreti::new()), None);
        let (_, parte, _spegni, _ponte) = avvio_su(dir.path(), "v2-completa.json");
        assert!(parte);
    }

    /// Il secondo clic di un doppio clic non vale: chi clicca due volte «Comincia» vede il passo di Claude. Un clic
    /// con calma e i tasti valgono.
    #[test]
    fn doppio_clic_a_ogni_cambio_di_passo() {
        let b = banco();
        b.nuova();
        let p = b.pannello();
        let ora = Instant::now();
        let ms = Duration::from_millis;
        b.ponte.benvenuto_cliccato(AVANTI, ora);
        b.ponte.benvenuto_cliccato(AVANTI, ora + ms(499));
        assert_eq!(b.passo(), Some(1), "da «Comincia» a «Più tardi»");
        b.ponte.benvenuto_cliccato(AVANTI, ora + ms(501));
        b.ponte.benvenuto_cliccato(AVANTI, ora + ms(600));
        assert_eq!(b.passo(), Some(2), "da «Più tardi» ad «Avanti»");
        b.ponte.benvenuto_cliccato(INDIETRO, ora + ms(1200));
        b.ponte.benvenuto_cliccato(INDIETRO, ora + ms(1300));
        assert_eq!(b.passo(), Some(1), "anche tornando");
        // Dal pannello: un clic vero, subito seguito da un tasto.
        b.passata_l_inerzia();
        let avanti = ElementHandle::find_by_accessible_label(&p, "Più tardi").next().unwrap();
        avanti.invoke_accessible_default_action();
        assert_eq!(b.passo(), Some(2));
        ElementHandle::find_by_accessible_label(&p, "Avanti").next().unwrap().invoke_accessible_default_action();
        assert_eq!(b.passo(), Some(2), "il pannello manda i clic per questa strada");
        passa(20);
        tasto(&p, Key::Return);
        assert_eq!(b.passo(), Some(3), "da tastiera resta com'era");
    }

    /// L'avvio con Windows ha lo stesso nome nel giro e nelle Impostazioni, su ogni sistema.
    #[test]
    fn avvio_con_windows_un_nome_solo() {
        let b = banco();
        b.nuova();
        b.avanti(4);
        let nome = b.pannello().get_benvenuto().avvio;
        let f = crate::FinestraImpostazioni::new().unwrap();
        b.ponte.collega_finestra(&f);
        f.set_sezione(5);
        f.show().unwrap();
        assert!(ElementHandle::find_by_accessible_label(&f, &nome).any(|e| e.accessible_role() == Some(AccessibleRole::Switch)), "{nome}");
    }

    /// Un testo che nasce con la vista non si annuncia: al primo passo e a ogni ritorno lo dice il pulsante col fuoco.
    /// Agli altri passi si annuncia da sé, e il pulsante tace.
    #[test]
    fn narrator_sente_il_testo_che_nasce() {
        let descrizione = |p: &Pannello, nome: &str| {
            let quello = ElementHandle::find_by_accessible_label(p, nome).find(|e| e.accessible_role() == Some(AccessibleRole::Button));
            quello.unwrap().accessible_description().unwrap_or_default().to_string()
        };
        let b = banco();
        b.ponte.casa().aggiorna_config(|c| c.claude.collegato = true);
        b.nuova();
        let p = b.pannello();
        assert!(descrizione(&p, "Comincia").starts_with("Ciao, sono isola. Sto qui in alto"));
        assert_eq!(descrizione(&p, "Salta il giro"), "");
        tasto(&p, Key::Return);
        passa(20);
        assert_eq!(descrizione(&p, "Avanti"), "", "si annuncia da sé");
        let _rx = b.ponte.permesso_di_prova(1, "s1", 10);
        passa(300);
        b.ponte.permesso_finito_di_prova(1);
        passa(300);
        assert_eq!(descrizione(&p, "Avanti"), "Collega Claude Code Claude Code è già collegato.");
    }

    /// Chiesto di nuovo mentre si vede già: il pannello torna davanti, col fuoco, allo stesso passo.
    #[test]
    fn chiesto_di_nuovo_riprende_il_fuoco() {
        let b = banco();
        b.nuova();
        b.avanti(2);
        let _p = b.pannello();
        let prima = b.aperture.get();
        b.ponte.benvenuto_apri();
        assert_eq!((b.aperture.get(), b.passo()), (prima + 1, Some(2)));
    }

    /// Con le Impostazioni aperte il pannello, che sta sempre sopra, si chiude al clic fuori; chiuse quelle, il
    /// giro torna da solo.
    #[test]
    fn con_le_impostazioni_aperte_il_clic_fuori_chiude() {
        let b = banco();
        let apertura = crate::pannello::Apertura::collega(&b._pillola, b.ponte.clone());
        b._pillola.show().unwrap();
        b.nuova();
        b.avanti(1);
        apertura.apri();
        passa(1000);
        let f = crate::FinestraImpostazioni::new().unwrap();
        *b.ponte.finestra.borrow_mut() = f.as_weak();
        apertura.fuoco_perso();
        passa(20);
        assert!(!apertura.aperto(), "non copre le Impostazioni");
        let prima = b.aperture.get();
        b.ponte.finestra_chiusa();
        assert_eq!((b.aperture.get(), b.passo()), (prima + 1, Some(1)));
    }

    /// Più permessi: il giro torna solo dopo l'ultimo, anche se si decide altrove. Se intanto l'utente è andato
    /// in un'altra pagina, il giro lo aspetta.
    #[test]
    fn piu_permessi_e_poi_il_giro() {
        let b = banco();
        b.ponte.casa().aggiorna_config(|c| c.claude.collegato = true);
        b.nuova();
        b.avanti(2);
        let p = b.pannello();
        let _uno = b.ponte.permesso_di_prova(1, "s1", 10);
        let _due = b.ponte.permesso_di_prova(2, "s2", 11);
        passa(700);
        b.ponte.permesso_finito_di_prova(1);
        passa(300);
        assert_eq!((p.get_vista().as_str(), etichetta_col_fuoco(&p).as_str()), ("agenti", "Nega"), "l'altro");
        b.ponte.permesso_finito_di_prova(2);
        passa(300);
        assert!(p.get_benvenuto_inerte(), "appena tornato");
        assert_eq!((p.get_vista().as_str(), b.passo()), (VISTA, Some(2)));

        let _tre = b.ponte.permesso_di_prova(3, "s1", 12);
        p.invoke_vai_alla_vista("collegamenti".into());
        passa(300);
        assert!(!b.ponte.benvenuto_trattiene(), "in un'altra pagina il clic fuori chiude");
        b.ponte.permesso_finito_di_prova(3);
        passa(300);
        assert_eq!(p.get_vista(), "collegamenti");
        b.ponte.benvenuto_apri();
        passa(300);
        assert_eq!((p.get_vista().as_str(), b.passo()), (VISTA, Some(2)), "il menu lo riporta");
    }

    /// Il pannello che si apre a giro in corso: sul giro, o sul permesso che aspetta già.
    #[test]
    fn apertura_a_giro_in_corso() {
        let b = banco();
        b.ponte.casa().aggiorna_config(|c| c.claude.collegato = true);
        b.nuova();
        b.avanti(3);
        b.ponte.chiedi_vista("casa");
        let p = b.pannello();
        assert_eq!((p.get_vista().as_str(), b.passo()), (VISTA, Some(3)), "non la vista chiesta");
        b.ponte.pannello_chiuso();
        drop(p);
        let rx = b.ponte.permesso_di_prova(1, "s1", 10);
        let p = b.pannello();
        assert_eq!((p.get_vista().as_str(), etichetta_col_fuoco(&p).as_str()), ("agenti", "Nega"));
        tasto(&p, Key::Return);
        assert_eq!(rx.try_recv(), Err(TryRecvError::Empty));
        b.ponte.permesso_finito_di_prova(1);
        passa(300);
        assert_eq!((p.get_vista().as_str(), b.passo()), (VISTA, Some(3)));
    }

    /// Le altre voci, quelle dell'aggiornamento comprese, non chiudono e non coprono il giro.
    #[test]
    fn le_altre_voci_non_toccano_il_giro() {
        let b = banco();
        b.nuova();
        b.avanti(1);
        let p = b.pannello();
        let pronta = crate::attenzione::voce_aggiornamento_pronto("3.1.0", true, Instant::now());
        let mut bloccante = pronta.clone();
        (bloccante.id, bloccante.livello) = ("prova.bloccante".into(), crate::attenzione::Livello::Bloccante);
        for voce in [pronta, bloccante] {
            b.ponte.metti_voce(voce, true);
            passa(300);
            assert_eq!((p.get_vista().as_str(), b.passo(), b.chiusure.get()), (VISTA, Some(1), 0));
            assert!(!p.get_benvenuto_inerte());
        }
        // Una lettera non apre la ricerca, Ctrl+K nemmeno.
        tasto(&p, "a");
        p.window().dispatch_event(WindowEvent::KeyPressed { text: Key::Control.into() });
        tasto(&p, "k");
        p.window().dispatch_event(WindowEvent::KeyReleased { text: Key::Control.into() });
        assert!(!p.get_ricerca_aperta());
    }

    /// Le Impostazioni chiudono il pannello, che starebbe loro sopra; chiuse quelle, il giro torna al suo passo.
    #[test]
    fn dopo_le_impostazioni_il_giro_torna() {
        let b = banco();
        b.ponte.finestra_chiusa();
        assert_eq!(b.aperture.get(), 0, "senza giro niente");
        b.nuova();
        b.avanti(1);
        let p = b.pannello();
        assert_eq!(etichetta_col_fuoco(&p), "Vedi cosa scrivo");
        tasto(&p, Key::Return);
        assert_eq!(b.impostazioni.get(), 1);
        b.ponte.pannello_chiuso();
        b.ponte.casa().aggiorna_config(|c| c.claude.collegato = true);
        b.ponte.finestra_chiusa();
        assert_eq!((b.aperture.get(), b.passo()), (2, Some(1)));
        let p = b.pannello();
        assert!(c_e(&p, "Claude Code è già collegato.") && !c_e(&p, "Vedi cosa scrivo"));
        assert_eq!(etichetta_col_fuoco(&p), "Avanti");
    }

    /// Il pannello non si chiude al clic fuori finché mostra il giro; finito, torna come sempre.
    #[test]
    fn clic_fuori_non_chiude() {
        let b = banco();
        let apertura = crate::pannello::Apertura::collega(&b._pillola, b.ponte.clone());
        b._pillola.show().unwrap();
        b.nuova();
        apertura.apri();
        passa(1000);
        apertura.fuoco_perso();
        passa(20);
        assert!(apertura.aperto(), "il giro resta");
        b.premi(SALTA);
        passa(20);
        assert!(!apertura.aperto(), "«Salta» lo chiude");
        // Senza giro il clic fuori chiude: la prova di sopra poteva fallire.
        apertura.apri();
        passa(1000);
        apertura.fuoco_perso();
        passa(20);
        assert!(!apertura.aperto());
    }
}
