//! I moduli del pannello nel ponte (ridisegno F1): il `Registro` (ordine, riassunti, livelli delle
//! voci) e il modello delle carte, che sopravvive al pannello come gli altri modelli.
//!
//! Nessun timer: un riassunto si ricalcola quando cambia un suo dato (`moduli_aggiorna`, chiamata
//! dai punti in cui il dato cambia), e solo a pannello aperto; da chiuso si segna `moduli_vecchi`
//! e all'apertura si ricalcola tutto una volta. Il modello si riscrive solo se un riassunto è
//! cambiato (`aggiorna_modello` tocca solo le righe diverse) e il tono dell'isola solo se è
//! diverso da quello mostrato.

use super::{aggiorna_modello, azione_delicata, luci_accese_ora, ponte, Ponte, MARGINE_SVEGLIA};
use crate::attenzione::Livello;
use crate::claude;
use crate::delicata::Esito;
use crate::finestra_impostazioni::{apri_al_punto, PUNTO_CASA, PUNTO_CHIAVE, PUNTO_CLAUDE, PUNTO_COLLEGAMENTI};
use crate::moduli::panoramica::{carte_della_pagina, decidi_prestito, ModoPanoramica, ID_COMPATTO, ID_NEGA, PRESTITO, RIMETTI, TIENI_QUI, TUTTE};
use crate::moduli::modulo::{attivo, interruttori, righe_ordine, spegnibile};
use crate::moduli::registro::{con_attivo, con_ospite, sposta, tono_ui};
use crate::moduli::{agenti, casa, collegamenti, pagina_agenti, pagina_casa, pagina_collegamenti, pc, Identita, Riassunto, Tono, FOCUS};
use crate::orologio::adesso_unix;
use crate::pannello::schede_ui;
use crate::{Pannello, TonoModuloUi};
use casa_core::config::ConfigModulo;
use slint::{Model, ModelRc, SharedString};
use std::time::{Duration, Instant};

/// D5: la `misura` di una carta si ricalcola al più ogni 5 s (e solo se si vede: `misura_serve`).
pub(super) const PASSO_MISURA: Duration = Duration::from_secs(5);

/// L'id con cui la guardia delle azioni delicate riconosce un elemento: «modulo/azione».
fn id_delicata(modulo: &str, azione: &str) -> String {
    format!("{modulo}/{azione}")
}

/// L'azione di una card delicata della Casa: il modulo è «casa» e l'azione «entity_id/verbo»
/// (`pagina_casa::azione_card`); ne dà (entity_id, verbo). Le azioni delle carte («casa.spegni»…)
/// non hanno la barra, quindi non sono mai card.
fn azione_di_casa<'a>(modulo: &str, azione: &'a str) -> Option<(&'a str, &'a str)> {
    if modulo != "casa" {
        return None;
    }
    azione.rsplit_once('/').filter(|(entity, verbo)| !entity.is_empty() && !verbo.is_empty())
}

/// Dove stanno i moduli nel pannello aperto: per ritrovarli dopo un ordine nuovo (`segui_ordine`).
pub(super) struct Posti {
    carte: Vec<SharedString>,
    /// Le tessere dell'Orologio, come indici delle carte.
    tessere: Vec<i32>,
    /// La carta della tessera in prestito (−1: nessuna).
    ospite: i32,
    compatti: Vec<SharedString>,
    schede: Vec<SharedString>,
}

impl Posti {
    pub(super) fn di(p: &Pannello) -> Posti {
        Posti {
            carte: p.get_moduli().iter().map(|m| m.id).collect(),
            tessere: p.get_tessere().iter().collect(),
            ospite: p.get_ospite(),
            compatti: p.get_compatti().iter().map(|c| c.id).collect(),
            schede: p.get_schede().iter().map(|s| s.id).collect(),
        }
    }

    /// Il bersaglio della Panoramica `fuoco` (`panoramica::ordine_tab`) nei posti `dopo`: la carta (`2k`) o il suo
    /// bottone (`2k + 1`) seguono il modulo; nell'Orologio un modulo passa fra tessera e compatto; −1 se non si
    /// vede più. Finito un prestito, dalla tessera dell'ospite o da «in prestito» il fuoco va al corpo della nuova
    /// quarta (F6): chi era lì guardava quel posto. Ciò che non è di un modulo (la voce, «Tutte le app») resta com'è.
    fn segui(&self, dopo: &Posti, fuoco: i32, orologio: bool) -> i32 {
        if fuoco == PRESTITO {
            return dopo.tessere.last().filter(|_| dopo.ospite < 0).map_or(fuoco, |k| 2 * k);
        }
        let (id, bottone) = match fuoco {
            0..ID_NEGA => (self.carte.get(fuoco as usize / 2), fuoco % 2),
            _ => (usize::try_from(fuoco - ID_COMPATTO).ok().and_then(|i| self.compatti.get(i)), 0),
        };
        let Some(id) = id else { return fuoco };
        let posto = |v: &[SharedString]| v.iter().position(|x| x == id).map(|i| i as i32);
        let carta = posto(&dopo.carte).filter(|k| !orologio || dopo.tessere.contains(k));
        let quarta = || dopo.tessere.last().filter(|_| orologio && fuoco < ID_NEGA && fuoco / 2 == self.ospite).map(|k| 2 * k);
        carta.map(|k| 2 * k + bottone).or_else(quarta).or_else(|| posto(&dopo.compatti).map(|i| ID_COMPATTO + i)).unwrap_or(-1)
    }

    /// La scheda `i` nei posti `dopo`; una uscita dalla barra lascia il fuoco a «Tutte le app», se c'è, o a
    /// quella che ne ha preso il posto.
    fn segui_scheda(&self, dopo: &Posti, i: i32) -> i32 {
        let posto = |id: &str| dopo.schede.iter().position(|x| x == id).map(|i| i as i32);
        self.schede.get(i as usize).and_then(|id| posto(id).or_else(|| posto(TUTTE))).unwrap_or(i)
    }
}

/// L'ordine è cambiato a pannello aperto (i modelli sono già riscritti; `prima`, com'erano): il fuoco segue il
/// modulo, non il posto.
pub(super) fn segui_ordine(p: &Pannello, prima: &Posti) {
    let dopo = Posti::di(p);
    let orologio = p.get_panoramica_mostrata() == 1;
    let segui = |fuoco| prima.segui(&dopo, fuoco, orologio);
    p.invoke_segui_ordine(segui(p.get_fuoco()), segui(p.get_fuoco_lasciato()), prima.segui_scheda(&dopo, p.get_fuoco_dock()));
}

/// Scrive il tono dell'isola solo se cambia.
fn scrivi_tono_isola(p: &Pannello, tono: TonoModuloUi) {
    if p.get_tono_isola() != tono {
        p.set_tono_isola(tono);
    }
}

impl Ponte {
    /// Il registro dei moduli, per i test (le schede lo leggono da `scrivi_schede`).
    #[cfg(test)]
    pub fn registro(&self) -> std::cell::Ref<'_, crate::moduli::registro::Registro> {
        self.registro.borrow()
    }

    /// Solo nei test: un registro con altri moduli (i moduli di prova, G0.3).
    #[cfg(test)]
    pub fn usa_registro(&self, r: crate::moduli::registro::Registro) {
        *self.registro.borrow_mut() = r;
    }

    /// Solo nei test: il modulo `id` dice `tono` (un riassunto di prova, «Prova» / «Riga») e le
    /// carte si riscrivono come per un dato vero.
    #[cfg(test)]
    pub fn tono_di_prova(&self, id: &'static str, tono: crate::moduli::Tono) {
        let r = Riassunto {
            tono,
            titolo: "Prova".into(),
            titolo_intero: None,
            titolo_numerico: false,
            sec: "Riga".into(),
            sec_intera: "Riga".into(),
            azione: None,
            r1: crate::moduli::R1::default(),
            misura: None,
        };
        if self.moduli_accetta(id, r) {
            self.moduli_scrivi();
        }
    }

    /// Impostazioni › Isola › Moduli (G1, Task 1, D4): accende o spegne un modulo che si può
    /// spegnere. La scelta si salva nell'ordine della configurazione (`registro::con_attivo`, tutti
    /// i moduli al loro posto), il registro si rifà (un modulo spento non c'è da nessuna parte:
    /// carte, schede, pillola) e il modulo con una vita propria si avvia o si ferma
    /// (`avvia_o_ferma`). Un id che non si spegne, che non esiste qui o che è già così non cambia
    /// nulla; l'interruttore torna comunque allo stato salvato.
    pub fn cambia_modulo_attivo(&self, id: &str, acceso: bool) {
        let moduli = self.registro.borrow().moduli().to_vec();
        let gia_cosi = self.casa.con_config(|c| attivo(&c.moduli, id)) == acceso;
        if spegnibile(id) && moduli.iter().any(|m| m.id == id) && !gia_cosi {
            // Col prestito in corso le tessere possono cambiare senza calare: il fuoco va ritrovato (F6).
            let p = self.pannello.borrow().upgrade().filter(|_| self.registro.borrow().prestito().is_some());
            let mut posti = p.as_ref().map(Posti::di);
            self.casa.aggiorna_config(|c| c.moduli = con_attivo(&c.moduli, &moduli, id, acceso));
            let config = self.casa.con_config(|c| c.moduli.clone());
            self.registro.borrow_mut().ricostruisci(&config);
            self.avvia_o_ferma(id, acceso);
            // Spento con la sua pagina aperta (revisione di G2.5): il pannello torna alla
            // Panoramica (fuoco sulla sua scheda) e, subito, la pagina si chiude come in
            // `pannello_aperto` (il `vista-cambiata` di Slint è differito): righe tolte, timer fermi.
            if !acceso {
                let aperto = self.pannello.borrow().upgrade().filter(|p| p.get_vista() == id);
                if let Some(p) = aperto {
                    posti = None;
                    p.invoke_vai_alla_vista("panoramica".into());
                    self.vista_claude(false);
                    self.vista_coda(false);
                    self.vista_pagina("panoramica");
                }
            }
            // Fuori dal prestito (D26): gli effetti che il Focus spento ha messo in coda (D14), la
            // corsa tolta dal disco e, riacceso, la sua carta («Pronto»: non aspetta dati).
            if id == FOCUS.id {
                self.focus_applica_effetti();
                // D22, C16: il guardiano è parte del Focus (spento → velo chiuso, gancio spento).
                #[cfg(any(windows, test))]
                self.guardiano_modulo(acceso);
                self.focus_salva();
                self.moduli_aggiorna(FOCUS.id);
                // La pagina aperta mostra la corsa tolta; il suo timer si ferma.
                self.segui_pagina_focus();
            }
            // L'Agenda spenta toglie anche le sue voci (H3); riaccesa, si legge al prossimo giro.
            #[cfg(any(windows, test))]
            if id == crate::moduli::AGENDA.id {
                self.google_modulo_da_capo(id);
                self.agenda_segui(Instant::now());
            }
            // Lo stesso per la Mail: i numeri e la voce.
            #[cfg(any(windows, test))]
            if id == crate::moduli::MAIL.id {
                self.google_modulo_da_capo(id);
                self.mail_segui();
            }
            // Disco spento: il giro si ferma, un'azione finisce il file che ha in mano, le voci spariscono.
            #[cfg(windows)]
            if id == crate::moduli::DISCO.id {
                self.disco_modulo(acceso);
            }
            // Un permesso che manca conta solo per un modulo acceso.
            #[cfg(any(windows, test))]
            self.google_riempi_aperta();
            // Spento, le sue attività spariscono dalla pillola e la sua sveglia non serve più.
            let ora = Instant::now();
            self.aggiorna_umore_a(ora);
            self.arma_sveglia_moduli(ora);
            // Il modello delle carte sempre; schede, fascia e Orologio solo a pannello aperto
            // (all'apertura `moduli_nel_pannello` li riscrive dal registro).
            self.moduli_scrivi();
            // Nella ricerca aperta uno spento non resta fra i risultati, uno riacceso ci torna.
            self.ricerca_aggiorna();
            if let Some((p, posti)) = p.zip(posti) {
                segui_ordine(&p, &posti);
            }
            // Le righe della Coda aperta non portano più (o portano di nuovo) alla sua pagina.
            if self.vista_coda.get() {
                self.coda_scrivi();
            }
        }
        self.scrivi_interruttori();
    }

    /// Impostazioni › Isola › Moduli (F6, D9): il modulo un posto più su o più giù (`registro::sposta`). Un
    /// ordine solo: si salva e vale subito per carte, tessere, barra, ricerca e pillola, anche a pannello
    /// aperto, dove il fuoco resta sul modulo che l'aveva (`segui_ordine`). Nessun modulo si avvia o si ferma.
    /// Al limite, o per un modulo che qui non c'è, non si salva niente.
    pub fn sposta_modulo(&self, id: &str, su: bool) {
        self.riordina(|config, moduli| sposta(config, moduli, id, su));
    }

    /// L'ordine salvato riscritto da `nuovo`, dappertutto. Se non cambia non si salva niente.
    fn riordina(&self, nuovo: impl FnOnce(&[ConfigModulo], &[&'static Identita]) -> Vec<ConfigModulo>) {
        let moduli = self.registro.borrow().moduli().to_vec();
        let prima = self.casa.con_config(|c| c.moduli.clone());
        self.casa.aggiorna_config(|c| c.moduli = nuovo(&c.moduli, &moduli));
        let config = self.casa.con_config(|c| c.moduli.clone());
        if config == prima {
            return;
        }
        let p = self.pannello.borrow().upgrade();
        let posti = p.as_ref().map(Posti::di);
        self.registro.borrow_mut().ricostruisci(&config);
        self.moduli_scrivi();
        if let Some((p, posti)) = p.zip(posti) {
            segui_ordine(&p, &posti);
        }
        self.aggiorna_umore_a(Instant::now());
        self.ricerca_aggiorna();
        self.scrivi_interruttori();
    }

    /// Una voce del menu di «in prestito» (F6): «Tieni qui» dà all'ospite il posto di chi gliel'ha ceduto, per
    /// sempre (`registro::con_ospite`); «Rimetti …» lo dice guardato e rimette chi c'era. Il prestito finisce
    /// subito e il fuoco va alla quarta tessera. Finito prima, non fa niente.
    pub fn prestito_scelto(&self, voce: &str) {
        let Some(x) = self.registro.borrow().prestito() else { return };
        if voce == TIENI_QUI {
            self.riordina(|config, moduli| con_ospite(config, moduli, x.ospite, x.cede));
        } else if voce == RIMETTI {
            let p = self.pannello.borrow().upgrade();
            let posti = p.as_ref().map(Posti::di);
            {
                let mut r = self.registro.borrow_mut();
                r.visto(x.ospite);
                r.usa_prestito(None);
            }
            self.moduli_scrivi();
            if let Some((p, posti)) = p.zip(posti) {
                segui_ordine(&p, &posti);
            }
        }
    }

    /// La vista `vista` è aperta: se è la pagina dell'ospite, l'utente l'ha guardato e il prestito finisce (F6).
    /// Tornando indietro il fuoco va alla quarta tessera di adesso. Richiamata non fa più nulla.
    pub(super) fn prestito_visto(&self, p: &Pannello, vista: &str) {
        if self.registro.borrow().prestito().is_none_or(|x| x.ospite != vista) {
            return;
        }
        {
            let mut r = self.registro.borrow_mut();
            r.visto(vista);
            r.usa_prestito(None);
        }
        let prima = Posti::di(p);
        crate::pannello::scrivi_orologio(p, &self.registro.borrow());
        p.invoke_segui_lasciata(prima.segui(&Posti::di(p), p.get_fuoco_lasciato(), p.get_panoramica_mostrata() == 1));
    }

    /// Avvia o ferma il modulo con una vita propria che ha questo id (G1.4: la Musica). Per un
    /// modulo senza (i quattro di F1) non c'è niente da fare.
    pub(super) fn avvia_o_ferma(&self, id: &str, acceso: bool) {
        if let Some(m) = self.moduli_vivi.borrow_mut().iter_mut().find(|m| m.identita().id == id) {
            if acceso {
                m.avvia();
            } else {
                m.ferma();
            }
        }
    }

    /// Solo nei test: un modulo con una vita propria (la Musica col servizio media finto).
    #[cfg(test)]
    pub fn usa_modulo_vivo(&self, m: Box<dyn crate::moduli::modulo::Modulo>) {
        self.moduli_vivi.borrow_mut().push(m);
    }

    /// Gli id dei moduli vivi.
    fn ids_vivi(&self) -> Vec<&'static str> {
        self.moduli_vivi.borrow().iter().map(|m| m.identita().id).collect()
    }

    /// La sveglia singola dei moduli vivi: al più vicino dei loro `prossimo_cambio` (la pausa che
    /// sparisce dalla pillola, la carta che dimentica il brano); nessuno, nessuna sveglia.
    pub(super) fn arma_sveglia_moduli(&self, ora: Instant) {
        let prossimo = self.moduli_vivi.borrow().iter().filter_map(|m| m.prossimo_cambio(ora)).min();
        match prossimo {
            Some(tra) => self.sveglia_moduli.start(slint::TimerMode::SingleShot, tra + MARGINE_SVEGLIA, || {
                if let Some(p) = ponte() {
                    p.sveglia_moduli_scattata_alle(Instant::now());
                }
            }),
            None => self.sveglia_moduli.stop(),
        }
    }

    /// La sveglia dei moduli vivi è scattata (`ora`): le loro carte, la pillola e la sveglia dopo.
    pub(crate) fn sveglia_moduli_scattata_alle(&self, ora: Instant) {
        // La fine del Focus (fatto, effetti tolti, corsa tolta dal disco), prima di carte e pillola.
        self.focus_alla_sveglia(ora);
        // La sveglia d'oblio della Musica: il brano vecchio si dimentica davvero (revisione di G1.4).
        #[cfg(any(windows, test))]
        self.musica_dimentica_alle(ora);
        // Gli avvisi dell'Agenda (H3): prima di carte e pillola, che ne dipendono.
        #[cfg(any(windows, test))]
        self.agenda_voci(ora);
        #[cfg(any(windows, test))]
        self.scrivi_pagina_agenda();
        for id in self.ids_vivi() {
            self.moduli_aggiorna(id);
        }
        self.aggiorna_umore_a(ora);
        self.arma_sveglia_moduli(ora);
    }

    /// D5: il ricalcolo della `misura` serve solo a pannello aperto (`p`) sulla Panoramica, per la
    /// carta visibile (nella Griglia quelle della pagina mostrata, nell'Orologio solo le tessere) di
    /// un modulo vivo al lavoro con una misura.
    fn misura_serve(&self, p: Option<&Pannello>) -> bool {
        let Some(p) = p.filter(|p| self.modelli_vivi.get() && p.get_vista() == "panoramica") else { return false };
        let orologio = ModoPanoramica::da_indice(p.get_panoramica_mostrata()) == ModoPanoramica::Orologio;
        let tessere: Vec<i32> = if orologio { p.get_tessere().iter().collect() } else { Vec::new() };
        let r = self.registro.borrow();
        let ordine = r.ordine_id();
        let pagina = carte_della_pagina(usize::try_from(p.get_pagina_mostrata()).unwrap_or(0), ordine.len());
        self.ids_vivi().into_iter().any(|id| {
            let mostrata = |i: usize| if orologio { tessere.contains(&(i as i32)) } else { pagina.contains(&i) };
            let visibile = ordine.iter().position(|o| *o == id).is_some_and(mostrata);
            visibile && r.riassunto(id).is_some_and(|x| x.misura.is_some() && x.tono == Tono::Attivo)
        })
    }

    /// Accende o spegne il ricalcolo della misura (D5) secondo `misura_serve`: un timer da
    /// `PASSO_MISURA` solo mentre serve.
    pub(super) fn segui_misura(&self, p: Option<&Pannello>) {
        if !self.misura_serve(p) {
            self.sveglia_misura.stop();
        } else if !self.sveglia_misura.running() {
            self.sveglia_misura.start(slint::TimerMode::Repeated, PASSO_MISURA + MARGINE_SVEGLIA, || {
                if let Some(p) = ponte() {
                    for id in p.ids_vivi() {
                        p.moduli_aggiorna(id);
                    }
                }
            });
        }
    }

    /// Le righe di Impostazioni › Isola › Moduli e gli interruttori del giro di benvenuto dalla
    /// configurazione (solo le righe cambiate) e, nello stesso punto, `focus-acceso` di Impostazioni › Focus (G3.5): il Focus
    /// spento con la finestra aperta rende subito inattiva la sezione. Anche le righe di
    /// Impostazioni › Avvisi (H2, Task 5): un modulo spento toglie le sue.
    pub(super) fn scrivi_interruttori(&self) {
        let (voci, righe, focus) = {
            let r = self.registro.borrow();
            self.casa.con_config(|c| {
                (interruttori(&c.moduli, r.moduli()), righe_ordine(&c.moduli, r.moduli()), attivo(&c.moduli, FOCUS.id))
            })
        };
        aggiorna_modello(&self.interruttori_moduli, voci);
        aggiorna_modello(&self.righe_ordine, righe);
        if let Some(f) = self.finestra.borrow().upgrade().filter(|f| f.get_focus_acceso() != focus) {
            f.set_focus_acceso(focus);
        }
        #[cfg(windows)]
        if let Some(f) = self.finestra.borrow().upgrade() {
            f.set_disco_acceso(self.casa.con_config(|c| attivo(&c.moduli, crate::moduli::DISCO.id)));
        }
        self.riempi_avvisi_aperta();
    }

    /// Riscrive le carte dal registro (solo le righe cambiate) e il tono dell'isola del pannello
    /// aperto (solo se diverso).
    pub(super) fn moduli_scrivi(&self) {
        let p = self.pannello.borrow().upgrade();
        self.moduli_scrivi_in(p.as_ref());
    }

    fn moduli_scrivi_in(&self, p: Option<&Pannello>) {
        let (voci, tono) = {
            let r = self.registro.borrow();
            (r.moduli_ui(), tono_ui(r.tono_isola()))
        };
        // L'elemento premuto non c'è più (o non ha più un'azione delicata): la pressione non vale.
        // Le card della Casa («casa/<entità>/<verbo>») non sono carte di modulo: la loro validità
        // la controlla `delicata_dopo_dati` sui dati veri, qui non si toccano (altrimenti ogni
        // campione del PC farebbe cadere la pressione).
        let premuto = self.delicata.borrow().premuto().map(str::to_owned);
        if let Some(id) = premuto {
            let e_card_di_casa = id.split_once('/').is_some_and(|(modulo, azione)| azione_di_casa(modulo, azione).is_some());
            if !e_card_di_casa && !voci.iter().any(|m| m.azione_delicata && id_delicata(&m.id, &m.azione_id) == id) {
                self.delicata.borrow_mut().annulla_se(&id);
            }
        }
        aggiorna_modello(&self.modello_moduli, voci);
        if let Some(p) = p {
            scrivi_tono_isola(p, tono);
            // Il tono di un modulo dà il segno e il nome per Narrator della sua scheda.
            self.scrivi_schede(p);
            // Un modulo che dà il primo riassunto cambia la fascia dell'Orologio («Avvio in corso»).
            self.scrivi_fascia(p);
            // Un tono che cambia fa entrare o uscire un compatto (G0.3).
            crate::pannello::scrivi_orologio(p, &self.registro.borrow());
        }
        // La misura di una carta al lavoro si ricalcola solo se si vede (D5): carte, modalità o
        // tessere cambiate possono accendere o spegnere il ricalcolo.
        self.segui_misura(p);
    }

    /// Riscrive le schede della barra per la vista di adesso (geometria, segni, nomi per Narrator) e quella
    /// accesa, e restituisce le righe riscritte: solo quelle cambiate (`aggiorna_modello`). La chiamano il
    /// cambio di vista (`vista-cambiata`) e della Panoramica mostrata (`panoramica-mostrata-cambiata`: «Tutte
    /// le app» e ritorno), la modalità scelta nelle Impostazioni e `moduli_scrivi`.
    pub fn scrivi_schede(&self, p: &Pannello) -> u64 {
        let salvata = ModoPanoramica::da_indice(p.get_panoramica());
        let di_passaggio = p.get_panoramica() != p.get_panoramica_mostrata();
        let schede = schede_ui(&self.registro.borrow(), p.get_vista().as_str(), salvata, di_passaggio);
        let riscritte = aggiorna_modello(&self.modello_schede, schede.voci);
        if p.get_scheda_attiva() != schede.attiva {
            p.set_scheda_attiva(schede.attiva);
        }
        if p.get_vista_senza_scheda() != schede.senza_scheda {
            p.set_vista_senza_scheda(schede.senza_scheda);
        }
        riscritte
    }

    /// Il pannello appena creato: i riassunti cambiati da chiuso si ricalcolano (una volta), il PC
    /// torna a «—» (i campioni ripartono con il pannello), poi il modello delle carte e il tono
    /// dell'isola, scritti una volta sola. Qui, e solo qui, si decide il prestito della quarta tessera (F6): coi
    /// toni di adesso e solo se la modalità salvata è l'Orologio.
    pub fn moduli_nel_pannello(&self, p: &Pannello) {
        if self.moduli_vecchi.replace(false) {
            // Anche i moduli vivi (la Musica): una lettura arrivata a pannello chiuso si vede ora.
            for id in ["agenti", "casa", "collegamenti"].into_iter().chain(self.ids_vivi()) {
                if let Some(r) = self.riassunto_di(id) {
                    self.moduli_accetta(id, r);
                }
            }
            let livelli = self.livelli_delle_voci();
            self.registro.borrow_mut().livelli_voci(&livelli);
        }
        // La voce e la modalità possono essere cambiate da chiuso (G0.2).
        let voce = self.voce_in_griglia(Some(p));
        let modulo = self.modulo_della_voce_mostrata();
        {
            let mut r = self.registro.borrow_mut();
            r.voce_mostrata(voce);
            r.modulo_della_voce(modulo);
        }
        self.moduli_accetta("pc", pc::riassunto(None));
        let orologio = self.casa.con_config(|c| ModoPanoramica::da_config(&c.panoramica)) == ModoPanoramica::Orologio;
        {
            let mut r = self.registro.borrow_mut();
            let prestito = if orologio { decidi_prestito(&r) } else { None };
            r.usa_prestito(prestito);
        }
        p.set_moduli(ModelRc::from(self.modello_moduli.clone()));
        p.set_schede(ModelRc::from(self.modello_schede.clone()));
        self.moduli_scrivi_in(Some(p));
    }

    /// Il riassunto di un modulo dai dati che il ponte tiene (il PC no: i suoi campioni arrivano
    /// dal thread del pannello, `moduli_aggiorna_con`); per un modulo vivo, il suo (`Modulo`).
    pub(super) fn riassunto_di(&self, id: &str) -> Option<Riassunto> {
        match id {
            "agenti" => {
                let pagina = self.permessi_della_pagina();
                Some(self.riassunto_agenti(&Self::permessi_dal_piu_vecchio(&pagina), adesso_unix()))
            }
            "casa" => {
                let (stato, menu, dati) = (self.stato.borrow(), self.menu.borrow(), self.dati_delle.borrow());
                // Le luci accese come si vedono adesso (con l'ottimismo dei tocchi): la stessa
                // vista della pagina e di «Spegni tutte».
                let accese = menu.as_deref().map_or(0, |m| luci_accese_ora(m, &self.ottimismo.borrow()).len());
                // Fuori servizio la carta dice da quanto, come la pagina (a minuti).
                Some(casa::riassunto_con_eta(&stato, menu.as_deref(), accese, dati.as_deref(), self.casa_fuori_da()))
            }
            "collegamenti" => Some(self.casa.con_config(|c| collegamenti::riassunto(&c.collegamenti))),
            _ => self.moduli_vivi.borrow().iter().find(|m| m.identita().id == id).map(|m| m.riassunto(Instant::now())),
        }
    }

    /// La carta di Agenti (e il suo `r1`, il titolo della sintesi della pagina) a un'ora data.
    /// `permessi`: i permessi che la pagina mostra, **uno per sessione con riga**, dal più vecchio
    /// (`permessi_dal_piu_vecchio`). È la stessa `permessi_della_pagina` della pagina: «{n} ti
    /// aspettano» conta le sessioni con un permesso, non i permessi, perché è il numero di righe
    /// che la pagina porta in alto.
    pub(super) fn riassunto_agenti(&self, permessi: &[agenti::PermessoInAttesa], ora: i64) -> Riassunto {
        let collegato = self.casa.con_config(|c| c.claude.collegato);
        let (cinque, sette) = self.limiti_a(ora);
        agenti::riassunto(collegato, &self.claude_sessioni.borrow(), (cinque.as_ref(), sette.as_ref()), permessi)
    }

    /// Un dato del modulo `id` è cambiato: a pannello aperto se ne ricalcola il riassunto e, se è
    /// cambiato, le carte si riscrivono; a pannello chiuso si segna solo da rifare all'apertura.
    pub fn moduli_aggiorna(&self, id: &'static str) {
        if !self.modelli_vivi.get() {
            self.moduli_vecchi.set(true);
            self.visti_da_chiuso();
            return;
        }
        if let Some(r) = self.riassunto_di(id) {
            if self.moduli_accetta(id, r) {
                self.moduli_scrivi();
            }
        }
    }

    /// D12 a pannello chiuso: il registro è fermo e all'apertura vedrebbe solo il tono finale, quindi un modulo
    /// già guardato che scende e risale non tornerebbe ospite. Qui si segue il tono vero dei soli `visti` (di
    /// solito nessuno, e non si calcola niente); riassunti, modelli e prestito non si toccano.
    fn visti_da_chiuso(&self) {
        let visti = self.registro.borrow().visti();
        if visti.is_empty() {
            return;
        }
        let livelli = self.livelli_delle_voci();
        for id in visti {
            if livelli.iter().any(|&(m, l)| m == id && Tono::da_livello(l).da_guardare()) {
                continue;
            }
            // Il PC da chiuso non ha campioni: vale il «—» con cui riparte all'apertura. Chi non ha altro da
            // chiedere tiene l'ultimo riassunto.
            let riassunto = if id == "pc" { Some(pc::riassunto(None)) } else { self.riassunto_di(id) };
            let riassunto = riassunto.or_else(|| self.registro.borrow().riassunto(id).cloned());
            if riassunto.is_some_and(|r| !r.tono.da_guardare()) {
                self.registro.borrow_mut().non_piu_visto(id);
            }
        }
    }

    /// Come `moduli_aggiorna`, col riassunto già calcolato da chi ha il dato (il PC, alla
    /// consegna di un campione). Da chiuso si scarta: all'apertura il PC riparte da «—».
    pub fn moduli_aggiorna_con(&self, id: &'static str, r: Riassunto) {
        if self.modelli_vivi.get() && self.moduli_accetta(id, r) {
            self.moduli_scrivi();
        }
    }

    /// Il riassunto passa al registro; vero se è cambiato. Uno fuori misura resta sullo stderr (il
    /// registro tiene quello di prima).
    fn moduli_accetta(&self, id: &'static str, r: Riassunto) -> bool {
        // Nella tessera dell'Orologio il bottone si vede sempre: i testi si misurano col bottone.
        let r = if self.casa.con_config(|c| ModoPanoramica::da_config(&c.panoramica)) == ModoPanoramica::Orologio {
            crate::moduli::per_tessera(r)
        } else {
            r
        };
        // La guardia di I1 (revisione finale di F3): un'azione nuova sulla carta di Casa nasce dove
        // c'era l'altra («Riprova» → «Spegni tutte» alla connessione, nella stessa casella).
        let azione = (id == "casa").then(|| r.azione.as_ref().map_or("", |a| a.id));
        let r = self.misura_al_passo(id, r, Instant::now());
        let esito = self.registro.borrow_mut().aggiorna(id, r);
        if let (Some(azione), Ok(_)) = (azione, &esito) {
            if self.azione_carta_casa.replace(azione) != azione && !azione.is_empty() {
                self.azione_casa_nata();
            }
        }
        esito.unwrap_or_else(|e| {
            eprintln!("riassunto scartato: {e}");
            false
        })
    }

    /// D5: se di un riassunto cambia solo la `misura` e l'ultima è stata scritta da meno di
    /// `PASSO_MISURA`, resta quella di prima (le letture del tempo della Musica non ridisegnano la
    /// carta più di una volta ogni 5 s); ogni altro cambio passa subito con la misura nuova.
    fn misura_al_passo(&self, id: &'static str, mut r: Riassunto, ora: Instant) -> Riassunto {
        let prima = self.registro.borrow().riassunto(id).map(|p| p.misura);
        let Some(prima) = prima.filter(|&m| m != r.misura) else { return r };
        let solo_misura = self.registro.borrow().riassunto(id).is_some_and(|p| *p == Riassunto { misura: p.misura, ..r.clone() });
        let mut alle = self.misura_alle.borrow_mut();
        let recente = alle.get(id).is_some_and(|&t| ora.saturating_duration_since(t) < PASSO_MISURA);
        if solo_misura && recente && prima.is_some() && r.misura.is_some() {
            r.misura = prima;
        } else {
            alle.insert(id, ora);
        }
        r
    }

    /// Il livello delle voci «In attesa» per modulo.
    fn livelli_delle_voci(&self) -> Vec<(&'static str, crate::attenzione::Livello)> {
        self.attese.borrow().ordinate().iter().map(|v| (v.fonte.modulo(), v.livello)).collect()
    }

    /// La Griglia mostra la voce che ti aspetta: la prima voce in attesa è bloccante (la stessa
    /// regola di `voce-mostrata` del pannello, che guarda la prima riga di `attese`). Nell'Orologio
    /// la voce sta al posto dell'orologio e non copre carte. La vista non conta: le carte si
    /// vedono solo nella Panoramica. La modalità è quella **mostrata** dal pannello `p` (revisione
    /// di G0.2: la configurazione può essere già cambiata senza che il pannello lo sappia; G0.3,
    /// D2: «Tutte le app» mostra la Griglia con l'Orologio salvato); senza pannello, quella salvata.
    fn voce_in_griglia(&self, p: Option<&Pannello>) -> bool {
        let prima_bloccante = self.attese.borrow().ordinate().first().is_some_and(|v| v.livello == Livello::Bloccante);
        let modo = match p {
            Some(p) => ModoPanoramica::da_indice(p.get_panoramica_mostrata()),
            None => self.casa.con_config(|c| ModoPanoramica::da_config(&c.panoramica)),
        };
        prima_bloccante && modo == ModoPanoramica::Griglia
    }

    /// Il modulo della voce che ti aspetta mostrata nella Panoramica (la prima voce in attesa, se è
    /// bloccante: la regola di `voce-mostrata` del pannello), in ogni modalità. Correzione dopo la
    /// revisione di G0.3: quel modulo non dà anche un compatto.
    fn modulo_della_voce_mostrata(&self) -> Option<&'static str> {
        self.attese.borrow().ordinate().first().filter(|v| v.livello == Livello::Bloccante).map(|v| v.fonte.modulo())
    }

    /// Le voci «In attesa» sono cambiate: alzano (o non alzano più) il tono delle carte e, con
    /// 5+ moduli, la voce che compare o sparisce copre o scopre la prima riga (G0.2). La chiama
    /// anche `panoramica-mostrata-cambiata`: con un'altra modalità o pagina si vedono altre carte, e
    /// il ricalcolo della misura (D5) le segue anche se nessuna è cambiata.
    pub(super) fn moduli_livelli(&self) {
        if !self.modelli_vivi.get() {
            self.moduli_vecchi.set(true);
            self.visti_da_chiuso();
            return;
        }
        let livelli = self.livelli_delle_voci();
        let p = self.pannello.borrow().upgrade();
        let voce = self.voce_in_griglia(p.as_ref());
        let modulo = self.modulo_della_voce_mostrata();
        let cambiato = {
            let mut r = self.registro.borrow_mut();
            let livelli = r.livelli_voci(&livelli);
            r.voce_mostrata(voce) | r.modulo_della_voce(modulo) | livelli
        };
        if cambiato {
            self.moduli_scrivi();
        } else {
            self.segui_misura(p.as_ref());
        }
    }

    /// Il bottone d'azione di una carta (`azione-modulo` del pannello): gli id delle azioni sono
    /// quelli dei moduli (`agenti::TERMINALE`…). Va chiamata solo subito dopo il gesto dell'utente.
    pub fn azione_modulo(&self, modulo: &str, azione: &str) {
        self.azione_modulo_alle(modulo, azione, Instant::now());
    }

    /// Il clic (o Invio) sul corpo di una carta senza pagina (`corpo-carta` del pannello): la
    /// Musica porta in primo piano l'app che suona (D7), la Mail apre Gmail o, se serve, Account Google (H3). Va chiamata solo subito dopo il gesto.
    pub fn corpo_carta(&self, modulo: &str) {
        if self.dal_velo_inerte(Instant::now()) {
            return;
        }
        // Un ospite senza pagina è guardato, ma la tessera non si muove sotto il puntatore (D12): il prestito
        // finisce alla prossima apertura.
        {
            let mut r = self.registro.borrow_mut();
            if r.prestito().is_some_and(|p| p.ospite == modulo) {
                r.visto(modulo);
            }
        }
        #[cfg(any(windows, test))]
        if modulo == crate::moduli::MUSICA.id {
            self.musica_in_primo_piano();
        } else if modulo == crate::moduli::MAIL.id {
            self.mail_corpo();
        }
    }

    /// L'azione delicata di una carta (ridisegno F5, Task 6): «tieni premuto» è partito.
    /// Vero se la pressione è **rifiutata** (l'interfaccia ferma il riempimento: non deve riempirsi
    /// 4 s senza effetto); falso se è cominciata.
    pub fn tieni_premuto(&self, modulo: &str, azione: &str, ora: Instant) -> bool {
        // Una card della Casa nata da meno di `GUARDIA_CASA` (la pagina è appena passata da uno stato
        // senza card a quello pieno) non comincia una pressione: come il primo clic, vale dopo. Anche
        // una pressione vecchia sullo stesso id non resta viva.
        if azione_di_casa(modulo, azione).is_some() && ora < self.card_casa_dal.get() {
            self.delicata.borrow_mut().rilascia();
            return true;
        }
        self.delicata.borrow_mut().premi(&id_delicata(modulo, azione), ora);
        false
    }

    /// Il «tieni premuto» è finito prima dei 4 s o è stato annullato (rilascio, puntatore uscito,
    /// pannello chiuso, azione cambiata).
    pub fn tieni_rilasciato(&self) {
        self.delicata.borrow_mut().rilascia();
    }

    /// Il timer da 4 s dell'interfaccia è scattato. La guardia vera sta qui: si esegue solo se
    /// `Delicata::conferma` ha visto la pressione da 4 s pieni sullo stesso elemento **e** il modulo
    /// ha ancora quell'azione, delicata (il cuscinetto sul timer sta nell'interfaccia: 4050 ms).
    /// L'esito dice se è successo qualcosa: `Rifiutata`, `SenzaEsecutore` o `Eseguita`.
    pub fn tieni_completato(&self, modulo: &str, azione: &str, ora: Instant) -> Esito {
        let confermata = self.delicata.borrow_mut().conferma(&id_delicata(modulo, azione), ora);
        // Una card della Casa non sta nel registro dei moduli: la sua seconda guardia è lo stato
        // vero dell'entità, riletto in `esegui_delicata_casa`.
        let ancora_delicata = azione_di_casa(modulo, azione).is_some()
            || self.registro.borrow().moduli_ui().iter().any(|m| m.id == modulo && m.azione_id == azione && m.azione_delicata);
        if !(confermata && ancora_delicata) {
            return Esito::Rifiutata;
        }
        if self.esegui_delicata(modulo, azione) {
            Esito::Eseguita
        } else {
            Esito::SenzaEsecutore
        }
    }

    /// `tieni_completato` e poi l'esito sulla card, per 3 s (Giro grafico, Task 6, A1): «Chiusura
    /// inviata» se il comando è partito, «Non partito, riprova» se la guardia ha detto no o nessuno
    /// sa eseguirlo. Solo per le card della Casa (le altre azioni delicate non hanno card). Il timer
    /// è uno, una tantum: dopo 3 s toglie l'esito e non resta nulla di acceso.
    pub fn tieni_completato_con_esito(&self, modulo: &str, azione: &str, ora: Instant) -> Esito {
        let esito = self.tieni_completato(modulo, azione, ora);
        if let Some((entity_id, verbo)) = azione_di_casa(modulo, azione) {
            let (testo, errore) = match esito {
                Esito::Eseguita => (pagina_casa::esito_inviato(verbo), false),
                Esito::Rifiutata | Esito::SenzaEsecutore => (pagina_casa::ESITO_NON_PARTITO, true),
            };
            *self.esito_casa.borrow_mut() = Some((entity_id.to_owned(), testo, errore));
            self.sveglia_esito_casa.start(slint::TimerMode::SingleShot, super::ESITO_PER, || {
                if let Some(p) = super::ponte() {
                    p.togli_esito_casa();
                }
            });
            self.casa_cambiata();
        }
        esito
    }

    /// Sono passati 3 s: l'esito sparisce dalla card.
    pub(super) fn togli_esito_casa(&self) {
        if self.esito_casa.borrow_mut().take().is_some() {
            self.casa_cambiata();
        }
    }

    /// Cosa fa un'azione delicata confermata; vero solo se il comando è stato mandato. Oggi la sola
    /// che ne ha uno è la card di Casa (garage, cancelli, serrature).
    fn esegui_delicata(&self, modulo: &str, azione: &str) -> bool {
        if let Some((entity_id, verbo)) = azione_di_casa(modulo, azione) {
            return self.esegui_delicata_casa(entity_id, verbo);
        }
        eprintln!("azione delicata confermata ma senza esecutore: {modulo} {azione}");
        false
    }

    /// Il comando di una card delicata della Casa, un'ultima volta ricontrollato sullo stato vero:
    /// la casa deve essere connessa e l'entità deve offrire adesso **proprio quel verbo** (una
    /// pressione cominciata su «Chiudi» non diventa mai «Apri»: se lo stato è cambiato, non parte
    /// nulla). Nessuno stato ottimistico: la porta vera la dice Home Assistant. `lock.open` non si
    /// usa mai (sbloccherebbe anche lo scrocco).
    fn esegui_delicata_casa(&self, entity_id: &str, verbo: &str) -> bool {
        if !self.connesso() {
            return false;
        }
        let azione = {
            let menu = self.menu.borrow();
            menu.as_ref().and_then(|m| super::entita(m, entity_id)).as_ref().and_then(azione_delicata)
        };
        let Some(azione) = azione.filter(|a| a.chiave() == verbo) else {
            eprintln!("azione delicata di {entity_id} non più valida: {verbo}");
            return false;
        };
        // Un «Non riuscito» di prima sparisce: il comando riparte.
        self.errori.borrow_mut().remove(entity_id);
        self.casa_cambiata();
        #[cfg(test)]
        self.comandi_delicati.borrow_mut().push((entity_id.to_owned(), azione.dominio, azione.servizio));
        self.casa.comando(entity_id, azione.dominio, azione.servizio, 0);
        true
    }

    /// Sono arrivati dati nuovi da Home Assistant: la pressione lunga su una card di Casa vale
    /// ancora solo se quell'entità offre ancora lo **stesso verbo**; garage che passa a «in
    /// chiusura», serratura bloccata, entità sparita o non disponibile: `annulla_se`. L'interfaccia
    /// ferma da sé il riempimento (la card cambia verbo).
    pub(super) fn delicata_dopo_dati(&self) {
        let Some(id) = self.delicata.borrow().premuto().map(str::to_owned) else { return };
        let Some((entity_id, verbo)) = id.strip_prefix("casa/").and_then(|resto| resto.rsplit_once('/')) else { return };
        let vale = {
            let menu = self.menu.borrow();
            menu.as_ref()
                .and_then(|m| super::entita(m, entity_id))
                .as_ref()
                .and_then(azione_delicata)
                .is_some_and(|a| a.chiave() == verbo)
        };
        if !vale {
            self.delicata.borrow_mut().annulla_se(&id);
        }
    }

    /// `azione_modulo` all'istante `ora`. «Spegni tutte» nei `GUARDIA_CASA` dopo che è nata
    /// un'azione della carta o della testata di Casa si ignora: il secondo clic su «Riprova» che
    /// intanto è diventato «Spegni tutte» non spegne la casa (revisione finale di F3, I1).
    pub(crate) fn azione_modulo_alle(&self, modulo: &str, azione: &str, ora: Instant) {
        if self.dal_velo_inerte(ora) {
            return;
        }
        match (modulo, azione) {
            ("agenti", agenti::TERMINALE) => {
                // La sessione di cui parla la carta, come il clic sulla sua riga nella vista.
                // Con un permesso in attesa la carta parla del permesso e non ha azione.
                let pagina = self.permessi_della_pagina();
                let permessi = Self::permessi_dal_piu_vecchio(&pagina);
                let impronta =
                    agenti::sessione_dell_azione(&self.claude_sessioni.borrow(), &permessi).map(|s| claude::id_sessione(&s.id));
                if let Some(impronta) = impronta {
                    self.claude_apri_terminale(&impronta);
                }
            }
            ("agenti", agenti::COLLEGA) => apri_al_punto(PUNTO_CLAUDE, || self.chiedi_impostazioni()),
            ("casa", casa::SPEGNI) => {
                if self.azione_casa_armata(ora) {
                    self.spegni_tutte();
                }
            }
            ("casa", casa::RIPROVA) => self.riprova_casa(),
            ("casa", casa::COLLEGA | casa::IMPOSTAZIONI) => apri_al_punto(PUNTO_CASA, || self.chiedi_impostazioni()),
            ("collegamenti", collegamenti::APRI) => {
                // Il più usato di adesso (lo stesso della carta), aperto come il clic sulla sua
                // card: se il browser parte il pannello si chiude, se no resta aperto con l'errore.
                let id = self.casa.con_config(|c| collegamenti::piu_usato(&c.collegamenti).map(|c| c.id.clone()));
                if let Some(id) = id {
                    self.lancia_collegamento(&id);
                }
            }
            ("collegamenti", collegamenti::AGGIUNGI) => apri_al_punto(PUNTO_COLLEGAMENTI, || self.chiedi_impostazioni()),
            // Il Focus (G2.3): l'azione, poi effetti, salvataggio, carta e pillola fuori dal prestito.
            ("focus", _) => self.focus_esegui(azione, "", ora),
            #[cfg(any(windows, test))]
            ("agenda", _) => self.agenda_azione(azione),
            #[cfg(any(windows, test))]
            ("mail", _) => self.mail_azione(azione),
            #[cfg(windows)]
            ("disco", _) => self.disco_azione(azione),
            // Le azioni dei moduli vivi le esegue il modulo (la Musica: avvia/pausa, solo con una
            // sessione).
            _ => {
                let eseguita = self.moduli_vivi.borrow_mut().iter_mut().any(|m| m.identita().id == modulo && m.azione(azione));
                if !eseguita {
                    eprintln!("azione di modulo sconosciuta: {modulo} {azione}");
                }
            }
        }
    }

    /// Un'azione di una pagina (`azione-pagina` del pannello, ridisegno F2): (id del modulo, id
    /// dell'azione, id della riga o ""). Nella pagina Agenti la riga è l'impronta della sessione:
    /// «Apri il terminale» la porta davanti (la stessa funzione della carta), «Collega» come la
    /// carta, «Dettagli» le schede delle API. Il permesso di una riga non è un'azione della pagina:
    /// lo decide il dettaglio stesso, dalla guardia di `azione-voce` (Task 7). Nella pagina Casa
    /// (ridisegno F3, Task 4b) «Spegni tutte», «Riprova» e «Collega» sono quelle della carta,
    /// «Spegni la stanza» spegne la stanza del filtro scelto. Va chiamata solo subito dopo il gesto
    /// dell'utente. In Collegamenti (Task 5) «Modifica» e «Aggiungi un collegamento» aprono le
    /// Impostazioni sulla scheda Collegamenti, come «Aggiungi» della carta. Nella pagina PC (Task 7)
    /// «Muto» mette o toglie il muto.
    pub fn azione_pagina(&self, modulo: &str, azione: &str, riga: &str) {
        self.azione_pagina_alle(modulo, azione, riga, Instant::now());
    }

    /// `azione_pagina` all'istante `ora`: «Spegni tutte» e «Spegni la stanza» passano dalla guardia
    /// di `azione_modulo_alle` (revisione finale di F3, I1).
    pub(crate) fn azione_pagina_alle(&self, modulo: &str, azione: &str, riga: &str, ora: Instant) {
        if self.dal_velo_inerte(ora) {
            return;
        }
        match (modulo, azione) {
            ("agenti", agenti::TERMINALE) => self.claude_apri_terminale(riga),
            ("agenti", agenti::COLLEGA) => self.azione_modulo(modulo, azione),
            ("agenti", agenti::RIPROVA) => self.riprova_aggiornamento(),
            ("agenti", pagina_agenti::DETTAGLI) => self.claude_apri_dettagli(),
            ("agenti", pagina_agenti::CHIAVE) => apri_al_punto(PUNTO_CHIAVE, || self.chiedi_impostazioni()),
            // Lo storico (H1, Task 8): la vista, il ritorno, «Copia richiesta» della riga e
            // «Accendilo» (le Impostazioni sullo storico). Solo su Windows.
            #[cfg(any(windows, test))]
            ("agenti", pagina_agenti::STORICO) => self.storico_apri(),
            #[cfg(any(windows, test))]
            ("agenti", pagina_agenti::SESSIONI) => self.storico_chiudi(),
            #[cfg(any(windows, test))]
            ("agenti", crate::storico::COPIA) => self.storico_copia(riga),
            #[cfg(any(windows, test))]
            ("agenti", pagina_agenti::ACCENDI) => {
                apri_al_punto(crate::finestra_impostazioni::PUNTO_STORICO, || self.chiedi_impostazioni());
            }
            ("casa", casa::SPEGNI | casa::RIPROVA | casa::COLLEGA | casa::IMPOSTAZIONI) => self.azione_modulo_alle(modulo, azione, ora),
            ("casa", pagina_casa::SPEGNI_PREFERITI) => {
                if self.azione_casa_armata(ora) {
                    self.spegni_preferite();
                }
            }
            ("casa", pagina_casa::SPEGNI_STANZA) => {
                if self.azione_casa_armata(ora) {
                    self.spegni_la_stanza_scelta();
                }
            }
            ("collegamenti", pagina_collegamenti::MODIFICA | collegamenti::AGGIUNGI) => {
                apri_al_punto(PUNTO_COLLEGAMENTI, || self.chiedi_impostazioni());
            }
            // La pagina del Focus (G2.5): la riga dice la modalità o l'interruttore.
            ("focus", _) => self.focus_esegui(azione, riga, ora),
            #[cfg(any(windows, test))]
            ("agenda", _) => self.agenda_azione_pagina(azione, riga),
            #[cfg(windows)]
            ("disco", _) => self.disco_azione_pagina(azione, riga),
            _ => eprintln!("azione di pagina sconosciuta: {modulo} {azione}"),
        }
    }
}

#[cfg(test)]
mod test {
    use super::super::con_claude::portati_davanti_prova;
    use crate::attenzione::Livello;
    use crate::delicata::Esito;
    use crate::moduli::casa;
    use crate::ponte::test::{luce, menu, ponte_di_prova, ponte_di_prova_con};
    use crate::test_ui::{etichetta_col_fuoco, tasto};
    use crate::{Pannello, TonoModuloUi};
    use casa_core::eventi::{CasaEvento, StatoConnessione};
    use claude_hook::evento::{EventoHook, TipoEvento};
    use i_slint_backend_testing::ElementHandle;
    use slint::platform::Key;
    use slint::{ComponentHandle, Model};
    use std::sync::Arc;
    use std::time::Instant;

    /// Il pannello nuovo prende le carte nell'ordine del registro e il tono dell'isola; un tono
    /// alzato da una voce arriva al pannello aperto.
    #[test]
    fn moduli_nel_pannello_e_tono_dell_isola() {
        let (_spegni, ponte, _pillola, _cartella) = ponte_di_prova();
        let p = Pannello::new().expect("pannello");
        ponte.moduli_nel_pannello(&p);
        let ids: Vec<String> = p.get_moduli().iter().map(|m| m.id.to_string()).collect();
        // L'ordine predefinito: su Windows c'è anche la Musica, dopo Agenti (G1); Disco no, è spento di serie.
        assert_eq!(ids, crate::moduli::disponibili().iter().filter(|m| crate::moduli::modulo::acceso_di_serie(m.id)).map(|m| m.id).collect::<Vec<_>>());
        // Claude non collegato: «Non collegato» (vuoto), primo a parità di priorità con la casa calma.
        assert_eq!(p.get_moduli().row_data(0).map(|m| m.titolo.to_string()).as_deref(), Some("Non collegato"));
        assert_eq!(p.get_tono_isola(), TonoModuloUi::Vuoto);

        *ponte.pannello.borrow_mut() = p.as_weak();
        assert!(ponte.registro.borrow_mut().livelli_voci(&[("agenti", Livello::Bloccante)]));
        ponte.moduli_scrivi();
        assert_eq!(p.get_tono_isola(), TonoModuloUi::Aspetta);
        assert_eq!(p.get_moduli().row_data(0).map(|m| m.tono), Some(TonoModuloUi::Aspetta));
    }

    /// Una voce bloccante della casa, come quelle di prova dei test qui sotto.
    fn voce_bloccante(id: &str) -> crate::attenzione::Voce {
        crate::attenzione::Voce {
            id: id.into(),
            livello: Livello::Bloccante,
            fonte: crate::attenzione::Fonte::Casa,
            titolo: "Prova".into(),
            dettaglio: String::new(),
            pulsanti: vec![],
            creata: Instant::now(),
            permesso: None,
            destinazione: "casa",
            raggruppa_come: None,
        }
    }

    /// G0.2: con 6 moduli, una voce bloccante (che la Griglia mostra sulla prima riga) fa dire
    /// «Aspetta» alle carte 0–3, coperte; risolta, tornano come prima. Nell'Orologio la voce sta
    /// al posto dell'orologio e non copre nessuna carta.
    #[test]
    fn carte_coperte_dalla_voce() {
        let (_spegni, ponte, _pillola, _cartella) = ponte_di_prova();
        *ponte.registro.borrow_mut() = crate::moduli::registro::Registro::con_moduli(&[], &crate::moduli::prove(6));
        let p = Pannello::new().expect("pannello");
        ponte.riempi(&p);
        ponte.pannello_aperto(&p);
        let parola = |k: usize| p.get_moduli().row_data(k).map(|m| m.parola.to_string()).unwrap_or_default();
        assert_eq!(p.get_moduli().row_count(), 6);
        assert_eq!(parola(0), "");
        ponte.metti_voce(voce_bloccante("prova.coperta"), false);
        for k in 0..4 {
            assert_eq!(parola(k), "Aspetta", "carta {k} coperta");
        }
        assert_eq!(parola(4), "", "la seconda riga resta com'è");
        ponte.togli_voce("prova.coperta");
        assert_eq!(parola(0), "", "risolta, la carta torna");

        ponte.scegli_panoramica(1);
        ponte.metti_voce(voce_bloccante("prova.orologio"), false);
        assert_eq!(parola(0), "", "nell'Orologio nessuna carta è coperta");
    }

    /// Revisione di G0.2: la copertura segue la modalità **mostrata** dal pannello, non quella
    /// salvata. Un pannello aperto in Orologio con la configurazione passata alla Griglia (senza
    /// che il pannello lo sappia) e un bloccante: nessun «Aspetta» sulle tessere. E il cambio di
    /// modalità dalle Impostazioni a pannello aperto, con la voce già lì, copre e scopre subito.
    #[test]
    fn copertura_dalla_modalita_del_pannello() {
        let (_spegni, ponte, _pillola, _cartella) = ponte_di_prova();
        *ponte.registro.borrow_mut() = crate::moduli::registro::Registro::con_moduli(&[], &crate::moduli::prove(6));
        ponte.casa().aggiorna_config(|c| c.panoramica = "orologio".into());
        let p = Pannello::new().expect("pannello");
        ponte.riempi(&p);
        ponte.pannello_aperto(&p);
        assert_eq!(p.get_panoramica(), 1, "il pannello in Orologio");
        let parola = |k: usize| p.get_moduli().row_data(k).map(|m| m.parola.to_string()).unwrap_or_default();

        ponte.casa().aggiorna_config(|c| c.panoramica = "griglia".into());
        ponte.metti_voce(voce_bloccante("prova.uno"), false);
        assert_eq!(p.get_panoramica(), 1, "il pannello non lo sa ancora");
        for k in 0..4 {
            assert_eq!(parola(k), "", "tessera {k}: l'Orologio mostrato non copre nulla");
        }

        // Dalle Impostazioni, con la voce già mostrata: Griglia → copre, Orologio → scopre.
        ponte.scegli_panoramica(1);
        ponte.scegli_panoramica(0);
        assert_eq!(p.get_panoramica(), 0);
        assert_eq!(parola(0), "Aspetta", "nella Griglia la voce copre la prima riga");
        ponte.scegli_panoramica(1);
        assert_eq!(parola(0), "", "di nuovo nell'Orologio la carta torna subito");
    }

    /// G1, Task 1: l'interruttore della Musica. Spenta: la scelta è salvata (tutti i moduli nell'ordine,
    /// lei con `attivo: false`), la sua carta e la sua scheda spariscono dal pannello aperto e il
    /// modulo si ferma; di nuovo spenta non succede nulla; Agenti non si spegne; riaccesa torna al suo
    /// posto e riparte. Su ogni sistema (il registro ha la Musica anche fuori da Windows, qui).
    #[test]
    fn interruttore_spegne_e_riaccende_il_modulo() {
        use crate::moduli::modulo::Modulo;
        use crate::moduli::{Identita, Riassunto, AGENTI, CASA, COLLEGAMENTI, MUSICA, PC};
        use std::cell::RefCell;
        use std::rc::Rc;
        struct Vivo(Rc<RefCell<Vec<&'static str>>>);
        impl Modulo for Vivo {
            fn identita(&self) -> &'static Identita {
                &MUSICA
            }
            fn avvia(&mut self) {
                self.0.borrow_mut().push("avvia");
            }
            fn ferma(&mut self) {
                self.0.borrow_mut().push("ferma");
            }
            fn riassunto(&self, _ora: Instant) -> Riassunto {
                Riassunto::primo_avvio("Prova")
            }
            fn azione(&mut self, _id: &str) -> bool {
                false
            }
        }
        let (_spegni, ponte, _pillola, _cartella) = ponte_di_prova();
        ponte.usa_registro(crate::moduli::registro::Registro::con_moduli(&[], &[&AGENTI, &MUSICA, &CASA, &PC, &COLLEGAMENTI]));
        let fatti = Rc::new(RefCell::new(Vec::new()));
        ponte.usa_modulo_vivo(Box::new(Vivo(fatti.clone())));
        let p = Pannello::new().expect("pannello");
        ponte.riempi(&p);
        ponte.pannello_aperto(&p);
        let ids = |p: &Pannello| p.get_moduli().iter().map(|m| m.id.to_string()).collect::<Vec<_>>();
        let schede = p.get_schede().row_count();
        assert_eq!(ids(&p), ["agenti", "musica", "casa", "pc", "collegamenti"]);

        ponte.cambia_modulo_attivo("musica", false);
        assert_eq!(ids(&p), ["agenti", "casa", "pc", "collegamenti"], "la carta sparisce");
        assert_eq!(p.get_schede().row_count(), schede, "la Musica non ha scheda (nessuna pagina): il dock non cambia");
        assert_eq!(ponte.registro().ordine_id(), ["agenti", "casa", "pc", "collegamenti"]);
        let salvato: Vec<(String, bool)> = ponte.casa().con_config(|c| c.moduli.iter().map(|m| (m.id.clone(), m.attivo)).collect());
        assert_eq!(salvato.len(), 5, "tutti i moduli al loro posto");
        assert_eq!(salvato[1], ("musica".to_owned(), false));
        assert_eq!(*fatti.borrow(), ["ferma"]);
        assert_eq!(ponte.interruttori_moduli.row_data(0).map(|i| i.acceso), Some(false), "l'interruttore lo dice");

        ponte.cambia_modulo_attivo("musica", false);
        ponte.cambia_modulo_attivo("agenti", false);
        assert_eq!(*fatti.borrow(), ["ferma"], "già spenta; Agenti non si spegne");
        assert_eq!(ids(&p).len(), 4);

        ponte.cambia_modulo_attivo("musica", true);
        assert_eq!(ids(&p), ["agenti", "musica", "casa", "pc", "collegamenti"], "riaccesa al suo posto");
        assert_eq!(*fatti.borrow(), ["ferma", "avvia"]);
        assert_eq!(ponte.interruttori_moduli.row_data(0).map(|i| i.acceso), Some(true));
    }

    /// I moduli come stanno in ogni posto che ne segue l'ordine: carte, schede, tessere, ricerca, pillola.
    fn ordini(ponte: &super::Ponte, p: &Pannello) -> [Vec<String>; 5] {
        ponte.cerca("");
        let ricerca = ponte.indice_ricerca().cerca("").into_iter().map(|v| v.id).collect();
        let carte: Vec<String> = p.get_moduli().iter().map(|m| m.id.to_string()).collect();
        let schede = p.get_schede().iter().map(|s| s.id.to_string()).collect();
        let tessere = p.get_tessere().iter().map(|i| carte[i as usize].clone()).collect();
        [carte, schede, tessere, ricerca, ponte.registro().ordine_id().into_iter().map(str::to_owned).collect()]
    }

    /// Il pannello aperto del ponte su questi moduli, con la tastiera pronta.
    fn aperto_su(ponte: &super::Ponte, moduli: &[&'static crate::moduli::Identita], panoramica: i32) -> Pannello {
        ponte.usa_registro(crate::moduli::registro::Registro::con_moduli(&[], moduli));
        apri(ponte, panoramica)
    }

    /// Il pannello del ponte, aperto coi moduli che ha adesso.
    fn apri(ponte: &super::Ponte, panoramica: i32) -> Pannello {
        let p = Pannello::new().expect("pannello");
        crate::pannello::collega_fuoco(&p);
        let debole = p.as_weak();
        p.on_vista_cambiata(move || {
            if let Some((ponte, p)) = super::ponte().zip(debole.upgrade()) {
                ponte.vista_cambiata(&p);
            }
        });
        ponte.riempi(&p);
        p.set_panoramica(panoramica);
        ponte.pannello_aperto(&p);
        p.set_aperto(true);
        p.show().expect("pannello mostrato");
        p.window().dispatch_event(slint::platform::WindowEvent::WindowActiveChanged(true));
        p.global::<crate::Fuochi>().set_pronti(true);
        i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_secs(1));
        p
    }

    fn passa_il_tempo() {
        for _ in 0..20 {
            i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(50));
        }
    }

    /// F6, D9: un ordine solo, salvato e subito vero dappertutto, a pannello aperto. Il fuoco resta sul
    /// modulo, che sia quello spostato o quello scavalcato.
    #[test]
    fn ordine_salvato_e_subito_vero() {
        use crate::moduli::{AGENTI, CASA, COLLEGAMENTI, MUSICA, PC};
        use slint::platform::Key;
        let (_spegni, ponte, _pillola, _cartella) = ponte_di_prova();
        let p = aperto_su(&ponte, &[&AGENTI, &MUSICA, &CASA, &PC, &COLLEGAMENTI], 1);
        let prima = ["agenti", "musica", "casa", "pc", "collegamenti"].map(str::to_owned);
        assert_eq!(ordini(&ponte, &p)[0], prima);
        ponte.scrivi_interruttori();

        ponte.sposta_modulo("collegamenti", true);
        ponte.sposta_modulo("collegamenti", true);
        let dopo = ["agenti", "musica", "collegamenti", "casa", "pc"].map(str::to_owned);
        let [carte, schede, tessere, ricerca, registro] = ordini(&ponte, &p);
        assert_eq!((&carte[..], &ricerca[..], &registro[..]), (&dopo[..], &dopo[..], &dopo[..]));
        assert_eq!(schede, ["panoramica", "agenti", "collegamenti", "casa", "pc"], "la Musica non ha una pagina");
        assert_eq!(tessere, dopo[..4]);
        assert_eq!(ponte.casa().con_config(|c| c.moduli.iter().map(|m| m.id.clone()).collect::<Vec<_>>()), dopo, "salvato");
        let righe: Vec<_> = ponte.righe_ordine.iter().map(|r| (r.id.to_string(), r.primo, r.ultimo)).collect();
        assert_eq!(righe[2], ("collegamenti".to_owned(), false, false));
        assert_eq!((&righe[0], &righe[4]), (&("agenti".to_owned(), true, false), &("pc".to_owned(), false, true)));

        // Il fuoco su una carta: seguono sia lo spostato sia lo scavalcato.
        tasto(&p, Key::Tab);
        while !etichetta_col_fuoco(&p).starts_with("Collegamenti") {
            assert_ne!(etichetta_col_fuoco(&p), "", "Collegamenti non si raggiunge");
            tasto(&p, Key::Tab);
        }
        ponte.sposta_modulo("collegamenti", true);
        passa_il_tempo();
        assert!(etichetta_col_fuoco(&p).starts_with("Collegamenti"), "{}", etichetta_col_fuoco(&p));
        ponte.sposta_modulo("musica", true);
        passa_il_tempo();
        assert!(etichetta_col_fuoco(&p).starts_with("Collegamenti"), "{}", etichetta_col_fuoco(&p));
        assert_eq!(ordini(&ponte, &p)[0], dopo, "scavalcato");
        // Sotto la ricerca aperta: i risultati seguono subito, il campo tiene il fuoco, e chiuso il velo torna lì.
        p.invoke_apri_ricerca("".into(), false);
        passa_il_tempo();
        ponte.sposta_modulo("collegamenti", true);
        passa_il_tempo();
        assert_eq!(p.get_risultati().row_data(1).map(|r| r.id.to_string()).as_deref(), Some("collegamenti"));
        assert_eq!(etichetta_col_fuoco(&p), "Cerca");
        ponte.sposta_modulo("collegamenti", false);
        p.invoke_chiudi_ricerca();
        passa_il_tempo();
        assert!(etichetta_col_fuoco(&p).starts_with("Collegamenti"), "{}", etichetta_col_fuoco(&p));
        // Dalla sua pagina e ritorno, spostato nel frattempo: il fuoco è di nuovo sulla sua carta.
        tasto(&p, Key::Return);
        assert_eq!(p.get_vista(), "collegamenti");
        ponte.sposta_modulo("collegamenti", true);
        ponte.sposta_modulo("collegamenti", true);
        assert_eq!((p.get_vista().as_str(), p.get_scheda_attiva()), ("collegamenti", 1));
        passa_il_tempo();
        tasto(&p, Key::Backspace);
        passa_il_tempo();
        assert!(etichetta_col_fuoco(&p).starts_with("Collegamenti"), "{}", etichetta_col_fuoco(&p));
        // Il fuoco sulla scheda.
        while !(etichetta_col_fuoco(&p).starts_with("Panoramica") && etichetta_col_fuoco(&p).contains("scheda")) {
            tasto(&p, Key::Tab);
        }
        tasto(&p, Key::RightArrow);
        assert!(etichetta_col_fuoco(&p).starts_with("Collegamenti, scheda 2"), "{}", etichetta_col_fuoco(&p));
        ponte.sposta_modulo("collegamenti", false);
        passa_il_tempo();
        assert!(etichetta_col_fuoco(&p).starts_with("Collegamenti, scheda 3"), "{}", etichetta_col_fuoco(&p));

        // Ai limiti, o un modulo che non c'è: niente da salvare.
        let salvati = ponte.casa().con_config(|c| c.moduli.clone());
        ponte.sposta_modulo("agenti", true);
        ponte.sposta_modulo("pc", false);
        ponte.sposta_modulo("futuro", true);
        assert_eq!(ponte.casa().con_config(|c| c.moduli.clone()), salvati);
    }

    /// F6: a pagine. La carta col fuoco che cambia pagina la porta con sé; se il fuoco è altrove la pagina
    /// resta; il modulo aperto che perde o prende la scheda lo dice alla barra.
    #[test]
    fn ordine_a_pagine() {
        use slint::platform::Key;
        let (_spegni, ponte, _pillola, _cartella) = ponte_di_prova();
        let p = aperto_su(&ponte, &crate::moduli::prove(9), 0);
        tasto(&p, Key::Tab);
        while !etichetta_col_fuoco(&p).starts_with("Prova 8") {
            tasto(&p, Key::RightArrow);
        }
        assert_eq!(p.get_pagina_mostrata(), 0);
        ponte.sposta_modulo("prova8", false);
        passa_il_tempo();
        assert_eq!(p.get_pagina_mostrata(), 1);
        assert!(etichetta_col_fuoco(&p).starts_with("Prova 8"), "{}", etichetta_col_fuoco(&p));
        // Un altro spostamento non muove né pagina né fuoco.
        ponte.sposta_modulo("prova2", true);
        passa_il_tempo();
        assert_eq!(p.get_pagina_mostrata(), 1);
        assert!(etichetta_col_fuoco(&p).starts_with("Prova 8"), "{}", etichetta_col_fuoco(&p));
        ponte.sposta_modulo("prova8", true);
        passa_il_tempo();
        assert_eq!(p.get_pagina_mostrata(), 0);

        // Aperto da una scheda, poi settimo: la barra non ha più la sua.
        p.invoke_vai_alla_vista("prova6".into());
        passa_il_tempo();
        assert_eq!((p.get_scheda_attiva(), p.get_vista_senza_scheda()), (6, false));
        ponte.sposta_modulo("prova6", false);
        assert_eq!((p.get_vista().as_str(), p.get_scheda_attiva(), p.get_vista_senza_scheda()), ("prova6", -1, true));
        assert_eq!(p.get_schede().row_data(6).map(|s| s.id.to_string()).as_deref(), Some("prova7"));
        passa_il_tempo();
        assert_eq!((p.get_scarto_contenuto(), p.get_fuoco_dock()), (0.0, 6), "il contenuto non scorre");
        ponte.sposta_modulo("prova6", true);
        assert_eq!((p.get_scheda_attiva(), p.get_vista_senza_scheda()), (6, false));
    }

    /// Con Tab fino al bersaglio che comincia per `nome`.
    fn tab_fino_a(p: &Pannello, nome: &str) {
        for _ in 0..40 {
            if etichetta_col_fuoco(p).starts_with(nome) {
                return;
            }
            tasto(p, Key::Tab);
        }
        panic!("«{nome}» non si raggiunge: il fuoco è su «{}»", etichetta_col_fuoco(p));
    }

    /// Sotto la ricerca aperta il fuoco lasciato su un compatto segue il suo modulo: se cambia posto nella
    /// fascia e se una tessera diventa un compatto. Il campo intanto tiene il fuoco.
    #[test]
    fn ordine_sotto_la_ricerca_segue_i_compatti() {
        use crate::moduli::Tono;
        for (id, nome, su) in [("prova6", "Prova 6,", true), ("prova4", "Prova 4,", false)] {
            let (_spegni, ponte, _pillola, _cartella) = ponte_di_prova();
            let p = aperto_su(&ponte, &crate::moduli::prove(6), 1);
            for id in ["prova4", "prova5", "prova6"] {
                ponte.tono_di_prova(id, Tono::Attivo);
            }
            tab_fino_a(&p, nome);
            p.invoke_apri_ricerca("".into(), false);
            passa_il_tempo();
            ponte.sposta_modulo(id, su);
            passa_il_tempo();
            assert_eq!(etichetta_col_fuoco(&p), "Cerca", "{id}: il campo tiene il fuoco");
            p.invoke_chiudi_ricerca();
            passa_il_tempo();
            assert!(etichetta_col_fuoco(&p).starts_with(nome), "{id}: il fuoco è su «{}»", etichetta_col_fuoco(&p));
            assert_eq!(p.get_fuoco(), crate::moduli::panoramica::ID_COMPATTO, "{id}: il primo compatto");
        }
    }

    /// Con una voce che non è un permesso la ricerca si apre: se la carta col fuoco finisce sotto la voce il
    /// campo lo tiene, e a velo chiuso il fuoco va sulla voce.
    #[test]
    fn ordine_sotto_la_ricerca_con_una_voce() {
        let (_spegni, ponte, _pillola, _cartella) = ponte_di_prova();
        let p = aperto_su(&ponte, &crate::moduli::prove(5), 0);
        let pulsante = crate::attenzione::Pulsante { id: "ok".into(), testo: "Ho capito".into(), delicato: false };
        ponte.metti_voce(crate::attenzione::Voce { pulsanti: vec![pulsante], ..voce_bloccante("prova.voce") }, false);
        passa_il_tempo();
        assert!(p.get_voce_mostrata());
        tab_fino_a(&p, "Prova 5");
        p.invoke_apri_ricerca("".into(), false);
        passa_il_tempo();
        assert!(p.get_ricerca_aperta());
        let armamenti = p.get_armamenti();
        ponte.sposta_modulo("prova5", true);
        passa_il_tempo();
        assert_eq!(etichetta_col_fuoco(&p), "Cerca", "il campo tiene il fuoco");
        p.invoke_chiudi_ricerca();
        passa_il_tempo();
        assert_eq!(etichetta_col_fuoco(&p), "Ho capito");
        assert_eq!(p.get_armamenti(), armamenti, "nessun riarmo");
    }

    /// Sotto la ricerca aperta il campo ha la tastiera: ciò che si scrive arriva lì.
    fn il_campo_tiene_la_tastiera(p: &Pannello, dove: &str) {
        passa_il_tempo();
        assert_eq!((p.get_ricerca_aperta(), etichetta_col_fuoco(p).as_str()), (true, "Cerca"), "{dove}");
        let prima = p.get_testo_ricerca();
        tasto(p, "p");
        assert_eq!(p.get_testo_ricerca(), format!("{prima}p"), "{dove}: la lettera va nel campo");
    }

    /// Un compatto si calma, o la carta in fondo se ne va, con la ricerca aperta: il campo tiene la tastiera, e a
    /// velo chiuso il fuoco è sul vicino.
    #[test]
    fn sotto_la_ricerca_sparisce_chi_aveva_il_fuoco() {
        use crate::moduli::{AGENTI, CASA, FOCUS, PC};
        let (_spegni, ponte, _pillola, _cartella) = ponte_di_prova();
        let p = aperto_su(&ponte, &crate::moduli::prove(6), 1);
        for id in ["prova5", "prova6"] {
            ponte.tono_di_prova(id, Tono::Attivo);
        }
        tab_fino_a(&p, "Prova 6,");
        p.invoke_apri_ricerca("".into(), false);
        for (id, vicino) in [("prova6", "Prova 5,"), ("prova5", "Prova 1,")] {
            ponte.tono_di_prova(id, Tono::Calmo);
            il_campo_tiene_la_tastiera(&p, id);
            p.invoke_chiudi_ricerca();
            passa_il_tempo();
            assert!(etichetta_col_fuoco(&p).starts_with(vicino), "{id}: il fuoco è su «{}»", etichetta_col_fuoco(&p));
            p.invoke_apri_ricerca("".into(), false);
        }

        let (_spegni, ponte, _pillola, _cartella) = ponte_di_prova();
        let p = aperto_su(&ponte, &[&AGENTI, &CASA, &PC, &FOCUS], 0);
        tab_fino_a(&p, "Focus");
        p.invoke_apri_ricerca("".into(), false);
        ponte.cambia_modulo_attivo("focus", false);
        il_campo_tiene_la_tastiera(&p, "la carta in fondo");
        p.invoke_chiudi_ricerca();
        passa_il_tempo();
        assert!(etichetta_col_fuoco(&p).starts_with("PC"), "il fuoco è su «{}»", etichetta_col_fuoco(&p));
    }

    /// Una voce che non è un permesso (la prova di un avviso, solo «Archivia») arriva e se ne va con la ricerca
    /// aperta: il campo tiene la tastiera, e a velo chiuso il fuoco è dove sarebbe andato.
    #[test]
    fn sotto_la_ricerca_arriva_una_voce_che_non_e_un_permesso() {
        for panoramica in [0, 1] {
            let (_spegni, ponte, _pillola, _cartella) = ponte_di_prova();
            let p = aperto_su(&ponte, &crate::moduli::prove(4), panoramica);
            tab_fino_a(&p, "Prova 2,");
            p.invoke_apri_ricerca("".into(), false);
            let voce = crate::attenzione::voce_di_prova_tipo(crate::avvisi::TipoAvviso::Permesso, Instant::now());
            let id = voce.id.clone();
            ponte.metti_voce(voce, false);
            il_campo_tiene_la_tastiera(&p, "arriva");
            assert!(p.get_voce_mostrata());
            p.invoke_chiudi_ricerca();
            passa_il_tempo();
            assert_eq!(etichetta_col_fuoco(&p), "Archivia", "{panoramica}");
            p.invoke_apri_ricerca("".into(), false);
            ponte.togli_voce(&id);
            il_campo_tiene_la_tastiera(&p, "se ne va");
            p.invoke_chiudi_ricerca();
            passa_il_tempo();
            assert!(etichetta_col_fuoco(&p).starts_with("Prova 1,"), "{panoramica}: il fuoco è su «{}»", etichetta_col_fuoco(&p));
        }
    }

    /// M3: un permesso vero chiude la ricerca. Il fuoco va su «Nega», mai da sé sul pulsante che porta al consenso,
    /// e Ctrl+Invio (armato: la guardia conta il tempo vero) non concede.
    #[test]
    fn un_permesso_vero_chiude_la_ricerca() {
        use slint::platform::WindowEvent;
        for panoramica in [0, 1] {
            let (_spegni, ponte, _pillola, _cartella) = ponte_di_prova();
            let p = aperto_su(&ponte, &crate::moduli::prove(4), panoramica);
            tab_fino_a(&p, "Prova 2,");
            p.invoke_apri_ricerca("".into(), false);
            let rx = ponte.permesso_di_prova(1, "s1", 1);
            passa_il_tempo();
            assert_eq!((p.get_ricerca_aperta(), etichetta_col_fuoco(&p).as_str()), (false, "Nega"), "{panoramica}");
            ponte.arma_di_prova();
            p.window().dispatch_event(WindowEvent::KeyPressed { text: Key::Control.into() });
            tasto(&p, Key::Return);
            p.window().dispatch_event(WindowEvent::KeyReleased { text: Key::Control.into() });
            assert!(rx.try_recv().is_err(), "niente concesso");
        }
    }

    /// Un modulo spento con la ricerca aperta esce subito dai risultati, e riacceso ci torna.
    #[test]
    fn sotto_la_ricerca_un_modulo_spento_non_resta() {
        use crate::moduli::{AGENTI, CASA, FOCUS};
        let (_spegni, ponte, _pillola, _cartella) = ponte_di_prova();
        let p = aperto_su(&ponte, &[&AGENTI, &FOCUS, &CASA], 0);
        let trovati = || p.get_risultati().iter().map(|r| r.id.to_string()).collect::<Vec<_>>();
        p.invoke_apri_ricerca("".into(), false);
        assert_eq!(trovati(), ["agenti", "focus", "casa"]);
        ponte.cambia_modulo_attivo("focus", false);
        assert_eq!(trovati(), ["agenti", "casa"], "spento");
        ponte.cambia_modulo_attivo("focus", true);
        assert_eq!(trovati(), ["agenti", "focus", "casa"], "riacceso");
        assert!(p.get_ricerca_aperta());
    }

    // ─── F6, Task 7: il prestito della quarta tessera ───

    use crate::moduli::Tono;

    /// Il ponte con `n` moduli di prova e l'Orologio salvato, a pannello chiuso.
    fn orologio_chiuso(ponte: &super::Ponte, n: usize) {
        orologio_coi_veri(ponte, &crate::moduli::prove(n));
    }

    /// Chiude il pannello e lo riapre.
    fn riapri(ponte: &super::Ponte, p: Pannello, panoramica: i32) -> Pannello {
        ponte.pannello_chiuso();
        p.hide().expect("pannello chiuso");
        drop(p);
        apri(ponte, panoramica)
    }

    fn tessere(p: &Pannello) -> Vec<i32> {
        p.get_tessere().iter().collect()
    }

    fn compatti(p: &Pannello) -> Vec<String> {
        p.get_compatti().iter().map(|c| c.id.to_string()).collect()
    }

    #[test]
    fn prestito_deciso_solo_all_apertura() {
        let (_spegni, ponte, _pillola, _cartella) = ponte_di_prova();
        orologio_chiuso(&ponte, 6);
        let p = apri(&ponte, 1);
        assert_eq!(tessere(&p), [0, 1, 2, 3]);
        ponte.tono_di_prova("prova6", Tono::Guarda);
        ponte.metti_voce(voce_bloccante("prova.voce"), false);
        ponte.togli_voce("prova.voce");
        assert_eq!((tessere(&p), compatti(&p)), (vec![0, 1, 2, 3], vec!["prova6".to_owned()]), "a pannello aperto un compatto");
        let p = riapri(&ponte, p, 1);
        assert_eq!((tessere(&p), compatti(&p)), (vec![0, 1, 2, 5], vec!["prova4".to_owned()]));
        assert!(p.get_moduli().row_data(5).is_some_and(|m| m.narratore.starts_with("Prova 6,")), "la tessera è la sua");
    }

    #[test]
    fn prestito_fermo_a_pannello_aperto() {
        let (_spegni, ponte, _pillola, _cartella) = ponte_di_prova();
        orologio_chiuso(&ponte, 7);
        ponte.tono_di_prova("prova6", Tono::Guarda);
        let p = apri(&ponte, 1);
        for (id, tono) in [("prova7", Tono::Aspetta), ("prova4", Tono::Attivo), ("prova6", Tono::Calmo)] {
            ponte.tono_di_prova(id, tono);
            passa_il_tempo();
            assert_eq!(tessere(&p), [0, 1, 2, 5], "{id} {tono:?}");
        }
        assert_eq!(compatti(&p), ["prova4", "prova7"], "chi ha ceduto per primo");
        ponte.tono_di_prova("prova7", Tono::Calmo);
        let p = riapri(&ponte, p, 1);
        assert_eq!((tessere(&p), compatti(&p)), (vec![0, 1, 2, 3], vec![]));
    }

    /// Da ogni ingresso alla sua pagina il prestito finisce, la quarta tessera torna e con lei il fuoco
    /// lasciato; riaprendo, l'ospite ha ancora da guardare ma non torna.
    #[test]
    fn prestito_finisce_aprendo_l_ospite() {
        type Ingresso<'a> = &'a dyn Fn(&super::Ponte, &Pannello);
        let tessera: Ingresso = &|_, p| {
            tab_fino_a(p, "Prova 6,");
            tasto(p, Key::Return);
        };
        let barra: Ingresso = &|_, p| {
            let scheda = p.get_schede().iter().find(|s| s.id == "prova6").expect("la scheda");
            let e = ElementHandle::find_by_accessible_label(p, &scheda.narratore).next().expect("nella barra");
            e.invoke_accessible_default_action();
        };
        let cifra: Ingresso = &|_, p| {
            use slint::platform::WindowEvent;
            p.window().dispatch_event(WindowEvent::KeyPressed { text: Key::Control.into() });
            tasto(p, "6");
            p.window().dispatch_event(WindowEvent::KeyReleased { text: Key::Control.into() });
        };
        let ricerca: Ingresso = &|ponte, p| {
            p.invoke_apri_ricerca("".into(), false);
            ponte.cerca("");
            ponte.apri_risultato("prova6", false);
        };
        let tutte: Ingresso = &|_, p| {
            tab_fino_a(p, "Tutte le app");
            tasto(p, Key::Return);
            passa_il_tempo();
            tab_fino_a(p, "Prova 6,");
            tasto(p, Key::Return);
        };
        let pillola: Ingresso = &|_, _| {};
        for (nome, entra) in [("tessera", tessera), ("barra", barra), ("cifra", cifra), ("ricerca", ricerca), ("tutte", tutte), ("pillola", pillola)] {
            let (_spegni, ponte, _pillola, _cartella) = ponte_di_prova();
            orologio_chiuso(&ponte, 6);
            ponte.tono_di_prova("prova6", Tono::Guarda);
            if nome == "pillola" {
                ponte.chiedi_vista("prova6");
            }
            let p = apri(&ponte, 1);
            if nome != "pillola" {
                assert_eq!(tessere(&p), [0, 1, 2, 5], "{nome}");
            }
            entra(&ponte, &p);
            passa_il_tempo();
            assert_eq!(p.get_vista(), "prova6", "{nome}");
            assert_eq!((tessere(&p), compatti(&p)), (vec![0, 1, 2, 3], vec!["prova6".to_owned()]), "{nome}");
            tasto(&p, Key::Backspace);
            passa_il_tempo();
            assert_eq!(p.get_vista(), "panoramica", "{nome}");
            match nome {
                "tessera" => assert!(etichetta_col_fuoco(&p).starts_with("Prova 4,"), "{}", etichetta_col_fuoco(&p)),
                "tutte" => assert!(etichetta_col_fuoco(&p).starts_with("Prova 6,"), "{}", etichetta_col_fuoco(&p)),
                _ => {}
            }
            let p = riapri(&ponte, p, 1);
            assert_eq!(tessere(&p), [0, 1, 2, 3], "{nome}: già guardato");
        }
        // La pagina di un altro modulo non lo tocca.
        let (_spegni, ponte, _pillola, _cartella) = ponte_di_prova();
        orologio_chiuso(&ponte, 6);
        ponte.tono_di_prova("prova6", Tono::Guarda);
        let p = apri(&ponte, 1);
        p.invoke_vai_alla_vista("prova4".into());
        passa_il_tempo();
        assert_eq!(tessere(&p), [0, 1, 2, 5]);
    }

    /// D12: la Mail non ha una pagina. Il clic la dice guardata, ma la tessera resta fino alla riapertura.
    #[test]
    fn prestito_di_mail_finisce_alla_riapertura() {
        use crate::moduli::{AGENTI, CASA, COLLEGAMENTI, MAIL, PC};
        let (_spegni, ponte, _pillola, _cartella) = ponte_di_prova();
        ponte.usa_registro(crate::moduli::registro::Registro::con_moduli(&[], &[&AGENTI, &CASA, &PC, &COLLEGAMENTI, &MAIL]));
        ponte.casa().aggiorna_config(|c| c.panoramica = "orologio".into());
        ponte.tono_di_prova("mail", Tono::Guarda);
        let p = apri(&ponte, 1);
        assert_eq!((tessere(&p), compatti(&p)), (vec![0, 1, 2, 4], vec!["collegamenti".to_owned()]));
        ponte.corpo_carta("collegamenti");
        let p = riapri(&ponte, p, 1);
        assert_eq!(tessere(&p), [0, 1, 2, 4], "il clic su un altro non conta");
        ponte.corpo_carta("mail");
        passa_il_tempo();
        assert_eq!(tessere(&p), [0, 1, 2, 4]);
        let p = riapri(&ponte, p, 1);
        assert_eq!((tessere(&p), compatti(&p)), (vec![0, 1, 2, 3], vec!["mail".to_owned()]));
    }

    /// Il ponte con questi moduli e l'Orologio salvato, a pannello chiuso davvero: il ponte di prova nasce coi
    /// modelli vivi, come a pannello aperto, e le voci arriverebbero subito al registro.
    fn orologio_coi_veri(ponte: &super::Ponte, moduli: &[&'static crate::moduli::Identita]) {
        ponte.usa_registro(crate::moduli::registro::Registro::con_moduli(&[], moduli));
        ponte.casa().aggiorna_config(|c| c.panoramica = "orologio".into());
        ponte.pannello_chiuso();
        assert!(!ponte.modelli_vivi.get());
    }

    fn voce_di(fonte: crate::attenzione::Fonte, id: &str, livello: Livello) -> crate::attenzione::Voce {
        crate::attenzione::Voce { livello, fonte, destinazione: fonte.modulo(), ..voce_bloccante(id) }
    }

    /// D12: una voce guardata e finita, poi una nuova, tutto a pannello chiuso: il modulo torna ospite. Senza
    /// la discesa (la nuova arriva prima che l'altra finisca) no.
    #[test]
    fn prestito_visto_e_sceso_a_pannello_chiuso() {
        use crate::attenzione::Fonte::Agenda;
        use crate::moduli::{AGENDA, AGENTI, CASA, COLLEGAMENTI, PC};
        for sceso in [true, false] {
            let (_spegni, ponte, _pillola, _cartella) = ponte_di_prova();
            orologio_coi_veri(&ponte, &[&AGENTI, &CASA, &PC, &COLLEGAMENTI, &AGENDA]);
            ponte.metti_voce(voce_di(Agenda, "agenda:1", Livello::Attenzione), false);
            let p = apri(&ponte, 1);
            assert_eq!(tessere(&p), [0, 1, 2, 4], "la voce è arrivata da chiuso");
            p.invoke_vai_alla_vista("agenda".into());
            passa_il_tempo();
            assert_eq!(tessere(&p), [0, 1, 2, 3]);
            let p = riapri(&ponte, p, 1);
            assert_eq!(tessere(&p), [0, 1, 2, 3], "già guardata");
            ponte.pannello_chiuso();
            if sceso {
                ponte.togli_voce("agenda:1");
            }
            ponte.metti_voce(voce_di(Agenda, "agenda:2", Livello::Attenzione), false);
            ponte.togli_voce("agenda:1");
            let p = riapri(&ponte, p, 1);
            assert_eq!(tessere(&p), if sceso { [0, 1, 2, 4] } else { [0, 1, 2, 3] }, "sceso: {sceso}");
        }
    }

    /// Lo stesso per Agenti col solo riassunto, senza voci: una sessione in errore riparte e sbaglia di nuovo.
    #[test]
    fn prestito_visto_e_sceso_col_solo_riassunto() {
        use crate::moduli::{AGENTI, CASA, COLLEGAMENTI, FOCUS, PC};
        for sceso in [true, false] {
            let (_spegni, ponte, _pillola, _cartella) = ponte_di_prova();
            orologio_coi_veri(&ponte, &[&CASA, &PC, &COLLEGAMENTI, &FOCUS, &AGENTI]);
            ponte.casa().aggiorna_config(|c| c.claude.collegato = true);
            let manda = |tipo, sequenza| ponte.claude_evento(evento("a", tipo), sequenza, Instant::now());
            let senza_voci = || {
                for id in crate::claude::id_voci("a") {
                    ponte.togli_voce(&id);
                }
                assert!(ponte.attese.borrow().ordinate().is_empty());
            };
            manda(TipoEvento::StopFailure, 1);
            senza_voci();
            let p = apri(&ponte, 1);
            assert_eq!(tessere(&p), [0, 1, 2, 4]);
            p.invoke_vai_alla_vista("agenti".into());
            passa_il_tempo();
            assert_eq!(tessere(&p), [0, 1, 2, 3]);
            ponte.pannello_chiuso();
            // Chiudendo, la sessione in errore rimette la sua voce: senza, la discesa la dice solo il riassunto.
            senza_voci();
            if sceso {
                manda(TipoEvento::UserPromptSubmit, 2);
                manda(TipoEvento::StopFailure, 3);
            }
            senza_voci();
            let p = riapri(&ponte, p, 1);
            assert_eq!(p.get_moduli().row_data(4).map(|m| m.tono), Some(TonoModuloUi::Errore));
            assert_eq!(tessere(&p), if sceso { [0, 1, 2, 4] } else { [0, 1, 2, 3] }, "sceso: {sceso}");
        }
    }

    /// Ognuno dei due rami «chiuso» vede da solo la discesa: oggi dopo una voce passano sempre entrambi.
    #[test]
    fn prestito_visto_scende_da_ogni_ramo_chiuso() {
        use crate::attenzione::Fonte::Agenda;
        use crate::moduli::{AGENDA, AGENTI, CASA, COLLEGAMENTI, PC};
        for ramo in [super::Ponte::moduli_livelli as fn(&super::Ponte), |p| p.moduli_aggiorna("casa")] {
            let (_spegni, ponte, _pillola, _cartella) = ponte_di_prova();
            orologio_coi_veri(&ponte, &[&AGENTI, &CASA, &PC, &COLLEGAMENTI, &AGENDA]);
            ponte.metti_voce(voce_di(Agenda, "agenda:1", Livello::Attenzione), false);
            let p = apri(&ponte, 1);
            p.invoke_vai_alla_vista("agenda".into());
            passa_il_tempo();
            ponte.pannello_chiuso();
            assert_eq!(ponte.registro.borrow().visti(), ["agenda"]);
            ponte.attese.borrow_mut().togli("agenda:1");
            ramo(&ponte);
            assert!(ponte.registro.borrow().visti().is_empty());
        }
    }

    /// Senza un modulo già guardato, da chiuso non si calcola nessun riassunto; con uno, solo il suo.
    #[test]
    fn prestito_da_chiuso_calcola_solo_i_visti() {
        use crate::attenzione::Fonte;
        use crate::moduli::modulo::Modulo;
        use crate::moduli::{Identita, Riassunto, AGENDA, AGENTI, CASA, COLLEGAMENTI, MUSICA, PC};
        use std::cell::Cell;
        use std::rc::Rc;
        struct Contato(&'static Identita, Rc<Cell<u32>>);
        impl Modulo for Contato {
            fn identita(&self) -> &'static Identita {
                self.0
            }
            fn avvia(&mut self) {}
            fn ferma(&mut self) {}
            fn riassunto(&self, _ora: Instant) -> Riassunto {
                self.1.set(self.1.get() + 1);
                Riassunto::primo_avvio("Prova")
            }
            fn azione(&mut self, _id: &str) -> bool {
                false
            }
        }
        let (_spegni, ponte, _pillola, _cartella) = ponte_di_prova();
        orologio_coi_veri(&ponte, &[&AGENTI, &CASA, &PC, &COLLEGAMENTI, &AGENDA, &MUSICA]);
        let (agenda, musica) = (Rc::new(Cell::new(0)), Rc::new(Cell::new(0)));
        ponte.usa_modulo_vivo(Box::new(Contato(&AGENDA, agenda.clone())));
        ponte.usa_modulo_vivo(Box::new(Contato(&MUSICA, musica.clone())));
        // Voci, un riassunto e i dati della casa: tutto ciò che a pannello aperto ricalcola.
        let succede = || {
            let prima = (agenda.get(), musica.get());
            ponte.metti_voce(voce_di(Fonte::Agenda, "agenda:1", Livello::Attenzione), false);
            ponte.moduli_aggiorna("musica");
            ponte.casa_cambiata();
            ponte.togli_voce("agenda:1");
            (agenda.get() - prima.0, musica.get() - prima.1)
        };
        assert_eq!(succede(), (0, 0), "mai aperto");
        ponte.metti_voce(voce_di(Fonte::Agenda, "agenda:0", Livello::Attenzione), false);
        let p = apri(&ponte, 1);
        p.invoke_vai_alla_vista("agenda".into());
        passa_il_tempo();
        ponte.pannello_chiuso();
        ponte.togli_voce("agenda:0");
        assert_eq!(succede(), (0, 0), "sceso: non è più da seguire");
        ponte.metti_voce(voce_di(Fonte::Agenda, "agenda:0", Livello::Attenzione), false);
        let p = riapri(&ponte, p, 1);
        p.invoke_vai_alla_vista("agenda".into());
        passa_il_tempo();
        ponte.pannello_chiuso();
        let prima = agenda.get();
        assert_eq!(succede(), (0, 0), "la voce lo tiene: il riassunto non serve");
        ponte.togli_voce("agenda:0");
        assert_eq!((agenda.get() - prima, musica.get() > 0), (1, true), "uno solo, quando la voce finisce");
    }

    /// La voce arrivata a pannello chiuso conta nella decisione: anche quella della batteria, che del PC è il
    /// solo modo di essere ospite (il riassunto, aprendo, riparte da «—»).
    #[test]
    fn prestito_per_la_batteria_quasi_scarica() {
        use crate::attenzione::SorveglianzaBatteria;
        use crate::moduli::{AGENTI, CASA, COLLEGAMENTI, FOCUS, PC};
        use crate::pc_stats::{LetturaBatteria, StatoBatteria};
        let (_spegni, ponte, _pillola, _cartella) = ponte_di_prova();
        orologio_coi_veri(&ponte, &[&AGENTI, &CASA, &COLLEGAMENTI, &FOCUS, &PC]);
        let lettura = |percentuale| {
            let l = LetturaBatteria { percentuale, stato: StatoBatteria::Scarica };
            SorveglianzaBatteria::default().osserva(&l, None, Instant::now()).expect("una voce")
        };
        ponte.metti_voce(lettura(15.0), false);
        let p = apri(&ponte, 1);
        assert_eq!(tessere(&p), [0, 1, 2, 3], "al 15 % è solo un'informazione");
        ponte.pannello_chiuso();
        ponte.metti_voce(lettura(9.0), false);
        let p = riapri(&ponte, p, 1);
        assert_eq!((tessere(&p), compatti(&p)), (vec![0, 1, 2, 4], vec!["focus".to_owned()]));
        // Guardata, con la carta che la dice anche lei; caricata da chiuso e di nuovo quasi scarica: torna.
        ponte.tono_di_prova("pc", Tono::Guarda);
        p.invoke_vai_alla_vista("pc".into());
        passa_il_tempo();
        assert_eq!(tessere(&p), [0, 1, 2, 3]);
        ponte.pannello_chiuso();
        ponte.togli_voce(crate::attenzione::ID_BATTERIA);
        ponte.metti_voce(lettura(9.0), false);
        let p = riapri(&ponte, p, 1);
        assert_eq!(tessere(&p), [0, 1, 2, 4]);
    }

    /// La voce bloccante arrivata a pannello chiuso si vede al posto dell'orologio: il suo modulo non è ospite.
    #[test]
    fn prestito_mai_per_la_voce_arrivata_da_chiuso() {
        use crate::attenzione::Fonte::Agenda;
        use crate::moduli::{AGENDA, AGENTI, CASA, COLLEGAMENTI, PC};
        let (_spegni, ponte, _pillola, _cartella) = ponte_di_prova();
        orologio_coi_veri(&ponte, &[&AGENTI, &CASA, &PC, &COLLEGAMENTI, &AGENDA]);
        ponte.metti_voce(voce_di(Agenda, "agenda:1", Livello::Attenzione), false);
        let p = apri(&ponte, 1);
        assert_eq!(tessere(&p), [0, 1, 2, 4]);
        ponte.pannello_chiuso();
        ponte.metti_voce(voce_di(Agenda, "agenda:2", Livello::Bloccante), false);
        let p = riapri(&ponte, p, 1);
        assert!(p.get_voce_mostrata());
        assert_eq!((tessere(&p), compatti(&p)), (vec![0, 1, 2, 3], vec![]));
    }

    /// Spento l'ospite o chi ha ceduto il prestito finisce; col fuoco sulla sua tessera, va alla quarta nuova.
    #[test]
    fn prestito_e_modulo_spento() {
        use crate::moduli::{AGENDA, AGENTI, CASA, COLLEGAMENTI, MAIL, PC};
        for (spento, dopo, quarta) in
            [("agenda", vec!["agenti", "casa", "pc", "mail"], "Mail"), ("mail", vec!["agenti", "casa", "pc", "collegamenti"], "Collegamenti")]
        {
            let (_spegni, ponte, _pillola, _cartella) = ponte_di_prova();
            ponte.usa_registro(crate::moduli::registro::Registro::con_moduli(&[], &[&AGENTI, &CASA, &PC, &MAIL, &COLLEGAMENTI, &AGENDA]));
            ponte.casa().aggiorna_config(|c| c.panoramica = "orologio".into());
            ponte.tono_di_prova("agenda", Tono::Guarda);
            let p = apri(&ponte, 1);
            let in_tessera = |p: &Pannello| ordini(&ponte, p)[2].clone();
            assert_eq!(in_tessera(&p), ["agenti", "casa", "pc", "agenda"]);
            tab_fino_a(&p, "Agenda");
            ponte.cambia_modulo_attivo(spento, false);
            passa_il_tempo();
            assert_eq!(in_tessera(&p), dopo, "spento {spento}");
            assert!(etichetta_col_fuoco(&p).starts_with(quarta), "spento {spento}: il fuoco è su «{}»", etichetta_col_fuoco(&p));
            assert_eq!(p.get_fuoco(), 2 * tessere(&p)[3], "spento {spento}: anche per i tasti, sul corpo");
        }
    }

    /// Chi ha ceduto si spegne dalla sua pagina: si torna alla Panoramica con lo scivolo di sempre.
    #[test]
    fn prestito_e_modulo_spento_dalla_sua_pagina() {
        use crate::moduli::{AGENDA, AGENTI, CASA, COLLEGAMENTI, FOCUS, PC};
        let (_spegni, ponte, _pillola, _cartella) = ponte_di_prova();
        ponte.usa_registro(crate::moduli::registro::Registro::con_moduli(&[], &[&AGENTI, &CASA, &PC, &FOCUS, &COLLEGAMENTI, &AGENDA]));
        ponte.casa().aggiorna_config(|c| c.panoramica = "orologio".into());
        ponte.tono_di_prova("agenda", Tono::Guarda);
        let p = apri(&ponte, 1);
        p.invoke_vai_alla_vista("focus".into());
        passa_il_tempo();
        assert_eq!(tessere(&p), [0, 1, 2, 5]);
        ponte.cambia_modulo_attivo("focus", false);
        i_slint_backend_testing::mock_elapsed_time(std::time::Duration::ZERO);
        assert_eq!((p.get_vista().as_str(), p.get_scarto_contenuto()), ("panoramica", -26.0));
        assert_eq!(tessere(&p), [0, 1, 2, 3]);
    }

    /// Un ordine nuovo che toglie il quarto posto a chi ha ceduto chiude il prestito, e il fuoco va alla quarta;
    /// gli altri spostamenti no.
    #[test]
    fn prestito_e_ordine_cambiato() {
        let (_spegni, ponte, _pillola, _cartella) = ponte_di_prova();
        orologio_chiuso(&ponte, 7);
        ponte.tono_di_prova("prova7", Tono::Guarda);
        let p = apri(&ponte, 1);
        let in_tessera = |p: &Pannello| ordini(&ponte, p)[2].clone();
        tab_fino_a(&p, "Prova 7,");
        ponte.sposta_modulo("prova7", true);
        ponte.sposta_modulo("prova2", true);
        passa_il_tempo();
        assert_eq!(in_tessera(&p), ["prova2", "prova1", "prova3", "prova7"], "il prestito resta");
        assert!(etichetta_col_fuoco(&p).starts_with("Prova 7,"), "{}", etichetta_col_fuoco(&p));
        ponte.sposta_modulo("prova4", false);
        passa_il_tempo();
        assert_eq!(in_tessera(&p), ["prova2", "prova1", "prova3", "prova5"]);
        assert!(etichetta_col_fuoco(&p).starts_with("Prova 5,"), "{}", etichetta_col_fuoco(&p));
        assert_eq!(p.get_fuoco(), 2 * tessere(&p)[3]);
        ponte.sposta_modulo("prova4", true);
        passa_il_tempo();
        assert_eq!(in_tessera(&p), ["prova2", "prova1", "prova3", "prova4"], "finito, a pannello aperto non torna");
    }

    #[test]
    fn niente_prestito_in_griglia() {
        let (_spegni, ponte, _pillola, _cartella) = ponte_di_prova();
        orologio_chiuso(&ponte, 6);
        ponte.casa().aggiorna_config(|c| c.panoramica = "griglia".into());
        ponte.tono_di_prova("prova6", Tono::Guarda);
        let p = apri(&ponte, 0);
        assert_eq!((ponte.registro().prestito(), tessere(&p)), (None, vec![0, 1, 2, 3]));
        ponte.scegli_panoramica(1);
        assert_eq!(tessere(&p), [0, 1, 2, 3], "si decide aprendo");
        let p = riapri(&ponte, p, 1);
        assert_eq!(tessere(&p), [0, 1, 2, 5]);
        tab_fino_a(&p, "Prova 6,");
        ponte.scegli_panoramica(0);
        passa_il_tempo();
        assert_eq!((ponte.registro().prestito(), tessere(&p)), (None, vec![0, 1, 2, 3]));
        assert!(etichetta_col_fuoco(&p).starts_with("Prova 6,"), "la sua carta: {}", etichetta_col_fuoco(&p));
        ponte.scegli_panoramica(1);
        assert_eq!(tessere(&p), [0, 1, 2, 3]);
    }

    /// M3: un prestito che finisce con un permesso mostrato non porta il fuoco su «Consenti» e non tocca i
    /// 600 ms, né dalla tessera dell'ospite né da «Nega».
    #[test]
    fn prestito_finito_con_la_voce_mostrata() {
        for (sulla_tessera, dopo) in [(true, "Prova 5,"), (false, "Nega")] {
            let (_spegni, ponte, _pillola, _cartella) = ponte_di_prova();
            orologio_chiuso(&ponte, 6);
            ponte.tono_di_prova("prova6", Tono::Guarda);
            let p = apri(&ponte, 1);
            let rx = ponte.permesso_di_prova(1, "s1", 1);
            passa_il_tempo();
            assert!(p.get_voce_mostrata());
            tab_fino_a(&p, if sulla_tessera { "Prova 6," } else { "Nega" });
            let armamenti = p.get_armamenti();
            // Armato: un consenso partito per errore non lo ferma la guardia, che conta il tempo vero.
            ponte.arma_di_prova();
            ponte.sposta_modulo("prova4", false);
            passa_il_tempo();
            assert_eq!(tessere(&p), [0, 1, 2, 3]);
            assert!(rx.try_recv().is_err(), "niente concesso");
            assert!(etichetta_col_fuoco(&p).starts_with(dopo), "{}", etichetta_col_fuoco(&p));
            assert_eq!(p.get_armamenti(), armamenti, "nessun riarmo");
        }
    }

    // ─── F6, Task 8: «Tieni qui» e «Rimetti …» ───

    /// L'Orologio con sei moduli di prova: il sesto è ospite al posto del quarto.
    fn con_prestito(ponte: &super::Ponte) -> Pannello {
        orologio_chiuso(ponte, 6);
        ponte.tono_di_prova("prova6", Tono::Guarda);
        let p = apri(ponte, 1);
        crate::pannello::collega_iniziali(&p);
        assert_eq!(tessere(&p), [0, 1, 2, 5]);
        p
    }

    const IN_PRESTITO: &str = "Prova 6, in prestito al posto di Prova 4";

    fn voce_menu(p: &Pannello, nome: &str) -> Option<ElementHandle> {
        ElementHandle::find_by_accessible_label(p, nome).next()
    }

    fn menu_aperto(p: &Pannello) -> bool {
        voce_menu(p, "Tieni qui").is_some()
    }

    /// Da tastiera: Tab fino al pulsante e Invio.
    fn apri_menu_prestito(p: &Pannello) {
        tab_fino_a(p, IN_PRESTITO);
        tasto(p, Key::Return);
        passa_il_tempo();
        assert_eq!(etichetta_col_fuoco(p), "Tieni qui");
    }

    /// Le voci coi nomi interi, i tasti del menu «⋯», Esc che chiude solo il menu e il fuoco che torna al
    /// pulsante; dopo la scelta va al corpo della quarta.
    #[test]
    fn menu_del_prestito_da_tastiera() {
        use i_slint_backend_testing::AccessibleRole;
        let (_spegni, ponte, _pillola, _cartella) = ponte_di_prova();
        let p = con_prestito(&ponte);
        let chiusure = std::rc::Rc::new(std::cell::Cell::new(0));
        let c = chiusure.clone();
        p.on_chiudi(move || c.set(c.get() + 1));
        tab_fino_a(&p, "Prova 6,");
        assert_eq!(p.get_fuoco(), 10);
        tasto(&p, Key::Tab);
        assert_eq!((etichetta_col_fuoco(&p).as_str(), p.get_fuoco()), (IN_PRESTITO, crate::moduli::panoramica::PRESTITO), "dopo la tessera");
        let pulsante = || voce_menu(&p, IN_PRESTITO).expect("il pulsante");
        assert_eq!(pulsante().accessible_role(), Some(AccessibleRole::Button));
        assert_eq!((pulsante().accessible_expandable(), pulsante().accessible_expanded()), (Some(true), Some(false)));

        apri_menu_prestito(&p);
        assert_eq!(pulsante().accessible_expanded(), Some(true));
        assert!(voce_menu(&p, "Menu In prestito").is_some());
        tasto(&p, Key::DownArrow);
        assert_eq!(etichetta_col_fuoco(&p), "Rimetti Prova 4");
        tasto(&p, Key::Tab);
        assert_eq!(etichetta_col_fuoco(&p), "Tieni qui", "gira intorno");
        tasto(&p, "r");
        assert_eq!(etichetta_col_fuoco(&p), "Rimetti Prova 4", "l'iniziale");
        tasto(&p, Key::Escape);
        passa_il_tempo();
        assert!(!menu_aperto(&p));
        assert_eq!((etichetta_col_fuoco(&p).as_str(), chiusure.get()), (IN_PRESTITO, 0), "il pannello resta");
        assert_eq!(tessere(&p), [0, 1, 2, 5]);

        apri_menu_prestito(&p);
        tasto(&p, Key::DownArrow);
        tasto(&p, Key::Return);
        passa_il_tempo();
        assert!(!menu_aperto(&p) && voce_menu(&p, IN_PRESTITO).is_none());
        assert_eq!((tessere(&p), compatti(&p)), (vec![0, 1, 2, 3], vec!["prova6".to_owned()]));
        assert_eq!(p.get_fuoco(), 6);
        assert!(etichetta_col_fuoco(&p).starts_with("Prova 4,"), "{}", etichetta_col_fuoco(&p));
    }

    /// «Tieni qui»: la tessera resta dov'è, senza il segno, salvata prima di chi ha ceduto e fissata; vale anche
    /// riaprendo, coi toni calmi.
    #[test]
    fn tieni_qui_si_salva() {
        let (_spegni, ponte, _pillola, _cartella) = ponte_di_prova();
        let p = con_prestito(&ponte);
        apri_menu_prestito(&p);
        tasto(&p, Key::Return);
        passa_il_tempo();
        let salvati = ponte.casa().con_config(|c| c.moduli.iter().map(|m| (m.id.clone(), m.fissato)).collect::<Vec<_>>());
        let atteso = ["prova1", "prova2", "prova3", "prova6", "prova4", "prova5"];
        assert_eq!(salvati, atteso.map(|id| (id.to_owned(), true)));
        let [carte, _, in_tessera, ricerca, registro] = ordini(&ponte, &p);
        assert_eq!((&carte[..], &ricerca[..], &registro[..]), (&atteso.map(str::to_owned)[..], &atteso.map(str::to_owned)[..], &atteso.map(str::to_owned)[..]));
        assert_eq!(in_tessera, atteso[..4]);
        assert_eq!((ponte.registro().prestito(), p.get_ospite(), menu_aperto(&p)), (None, -1, false));
        assert!(voce_menu(&p, IN_PRESTITO).is_none(), "niente segno");
        assert_eq!(p.get_fuoco(), 6);
        assert!(etichetta_col_fuoco(&p).starts_with("Prova 6,"), "{}", etichetta_col_fuoco(&p));
        ponte.tono_di_prova("prova6", Tono::Calmo);
        let p = riapri(&ponte, p, 1);
        assert_eq!(ordini(&ponte, &p)[2], atteso[..4]);
        // Finito il prestito una scelta arrivata tardi non fa niente.
        ponte.prestito_scelto("tieni");
        ponte.prestito_scelto("rimetti");
        assert_eq!(ordini(&ponte, &p)[2], atteso[..4]);
    }

    /// D12: dopo «Rimetti …» lo stesso modulo non torna ospite finché il suo tono non scende. L'ordine salvato
    /// non cambia.
    #[test]
    fn rimetti_non_si_ripete() {
        let (_spegni, ponte, _pillola, _cartella) = ponte_di_prova();
        let p = con_prestito(&ponte);
        let salvati = ponte.casa().con_config(|c| c.moduli.clone());
        apri_menu_prestito(&p);
        tasto(&p, Key::UpArrow);
        tasto(&p, Key::Space);
        passa_il_tempo();
        assert_eq!(tessere(&p), [0, 1, 2, 3]);
        assert_eq!(ponte.casa().con_config(|c| c.moduli.clone()), salvati);
        let p = riapri(&ponte, p, 1);
        assert_eq!(tessere(&p), [0, 1, 2, 3], "già guardato");
        ponte.tono_di_prova("prova6", Tono::Calmo);
        ponte.tono_di_prova("prova6", Tono::Guarda);
        let p = riapri(&ponte, p, 1);
        assert_eq!(tessere(&p), [0, 1, 2, 5], "sceso e risalito");
    }

    /// Il prestito finisce sotto il menu aperto: il menu se ne va e il fuoco è sulla quarta. Col fuoco sul solo
    /// pulsante, lo stesso.
    #[test]
    fn menu_si_chiude_se_il_prestito_finisce() {
        type Fine<'a> = &'a dyn Fn(&super::Ponte);
        let ordine: Fine = &|ponte| ponte.sposta_modulo("prova4", false);
        let griglia: Fine = &|ponte| ponte.scegli_panoramica(0);
        for (nome, finisce, quarta) in [("ordine", ordine, "Prova 5,"), ("griglia", griglia, "Prova 4,")] {
            for aperto in [true, false] {
                let (_spegni, ponte, _pillola, _cartella) = ponte_di_prova();
                let p = con_prestito(&ponte);
                if aperto {
                    apri_menu_prestito(&p);
                } else {
                    tab_fino_a(&p, IN_PRESTITO);
                }
                finisce(&ponte);
                passa_il_tempo();
                assert_eq!((tessere(&p), menu_aperto(&p)), (vec![0, 1, 2, 3], false), "{nome}");
                assert!(etichetta_col_fuoco(&p).starts_with(quarta), "{nome}, menu {aperto}: il fuoco è su «{}»", etichetta_col_fuoco(&p));
                tasto(&p, Key::Return);
                passa_il_tempo();
                assert_eq!(p.get_vista(), if nome == "ordine" { "prova5" } else { "prova4" }, "i tasti sono del pannello");
            }
        }
        // Spento l'ospite.
        use crate::moduli::{AGENDA, AGENTI, CASA, COLLEGAMENTI, MAIL, PC};
        let (_spegni, ponte, _pillola, _cartella) = ponte_di_prova();
        orologio_coi_veri(&ponte, &[&AGENTI, &CASA, &PC, &MAIL, &COLLEGAMENTI, &AGENDA]);
        ponte.tono_di_prova("agenda", Tono::Guarda);
        let p = apri(&ponte, 1);
        ponte.tono_di_prova("agenda", Tono::Guarda);
        tab_fino_a(&p, "Agenda, in prestito al posto di Mail");
        tasto(&p, Key::Return);
        assert!(menu_aperto(&p));
        ponte.cambia_modulo_attivo("agenda", false);
        passa_il_tempo();
        assert!(!menu_aperto(&p));
        assert!(etichetta_col_fuoco(&p).starts_with("Mail"), "{}", etichetta_col_fuoco(&p));
    }

    /// Un ordine che non tocca il prestito lascia il menu aperto. Una vista chiesta da Rust e la ricerca lo
    /// chiudono; tornando con Backspace il fuoco è sulla tessera dell'ospite, o su quella che ne ha preso il posto.
    #[test]
    fn menu_del_prestito_e_il_resto_del_pannello() {
        let (_spegni, ponte, _pillola, _cartella) = ponte_di_prova();
        let p = con_prestito(&ponte);
        apri_menu_prestito(&p);
        ponte.sposta_modulo("prova2", true);
        passa_il_tempo();
        assert_eq!((menu_aperto(&p), etichetta_col_fuoco(&p).as_str()), (true, "Tieni qui"));
        p.invoke_vai_alla_vista("prova5".into());
        passa_il_tempo();
        assert!(!menu_aperto(&p));
        tasto(&p, Key::Backspace);
        passa_il_tempo();
        assert!(etichetta_col_fuoco(&p).starts_with("Prova 6, "), "{}", etichetta_col_fuoco(&p));
        assert_eq!(p.get_fuoco(), 10);

        apri_menu_prestito(&p);
        p.invoke_apri_ricerca("".into(), false);
        passa_il_tempo();
        assert_eq!((menu_aperto(&p), etichetta_col_fuoco(&p).as_str()), (false, "Cerca"));
        ponte.sposta_modulo("prova4", false);
        passa_il_tempo();
        assert_eq!(etichetta_col_fuoco(&p), "Cerca", "il campo tiene il fuoco");
        p.invoke_chiudi_ricerca();
        passa_il_tempo();
        assert!(etichetta_col_fuoco(&p).starts_with("Prova 5,"), "{}", etichetta_col_fuoco(&p));

        let (_spegni, ponte, _pillola, _cartella) = ponte_di_prova();
        let p = con_prestito(&ponte);
        tab_fino_a(&p, IN_PRESTITO);
        p.invoke_vai_alla_vista("prova6".into());
        passa_il_tempo();
        tasto(&p, Key::Backspace);
        passa_il_tempo();
        assert!(etichetta_col_fuoco(&p).starts_with("Prova 4,"), "{}", etichetta_col_fuoco(&p));
    }

    /// M3: un permesso che arriva sotto il menu aperto fa quello che fa con «⋯»: il menu resta, il fuoco pure, e
    /// Ctrl+Invio non concede. Chiuso il menu il fuoco torna al pulsante; né il menu né le sue scelte toccano i 600 ms.
    #[test]
    fn permesso_sotto_un_menu_aperto() {
        use slint::platform::WindowEvent;
        use crate::ponte::con_claude::test::armato_dal;
        // «Consenti» armato prima: la guardia conta il tempo vero, e un consenso partito qui per errore lo
        // scarterebbe lei. Dà la fine dell'armamento, che poi non si deve più muovere.
        let ctrl_invio = |ponte: &super::Ponte, p: &Pannello| {
            ponte.arma_di_prova();
            let dal = armato_dal(ponte);
            p.window().dispatch_event(WindowEvent::KeyPressed { text: Key::Control.into() });
            tasto(p, Key::Return);
            p.window().dispatch_event(WindowEvent::KeyReleased { text: Key::Control.into() });
            dal
        };
        for (pulsante, riga, scelta) in [("Altre opzioni", "Impostazioni", ""), (IN_PRESTITO, "Tieni qui", "tieni"), (IN_PRESTITO, "Tieni qui", "rimetti")] {
            let (_spegni, ponte, _pillola, _cartella) = ponte_di_prova();
            let p = con_prestito(&ponte);
            crate::pannello::riempi_menu(&p, &crate::sistema::menu::voci_pannello(false, &[], false));
            tab_fino_a(&p, pulsante);
            tasto(&p, Key::Return);
            passa_il_tempo();
            assert_eq!(etichetta_col_fuoco(&p), riga);
            let rx = ponte.permesso_di_prova(1, "s1", 1);
            passa_il_tempo();
            assert!(p.get_voce_mostrata());
            let armamenti = p.get_armamenti();
            assert_eq!(etichetta_col_fuoco(&p), riga, "{pulsante}: il menu tiene il fuoco");
            let dal = ctrl_invio(&ponte, &p);
            assert!(rx.try_recv().is_err(), "{pulsante}: a menu aperto niente concesso");
            assert_eq!(etichetta_col_fuoco(&p), riga, "{pulsante}");
            tasto(&p, Key::Escape);
            passa_il_tempo();
            assert_eq!(etichetta_col_fuoco(&p), pulsante);
            assert_eq!(armato_dal(&ponte), dal, "{pulsante}: il menu non riarma");
            let mut dal = ctrl_invio(&ponte, &p);
            assert!(rx.try_recv().is_err(), "{pulsante}: dal pulsante niente concesso");
            if !scelta.is_empty() {
                tasto(&p, Key::Return);
                passa_il_tempo();
                if scelta == "rimetti" {
                    tasto(&p, Key::DownArrow);
                }
                tasto(&p, Key::Return);
                passa_il_tempo();
                assert_eq!(ponte.registro().prestito(), None, "{scelta}");
                assert!(etichetta_col_fuoco(&p).starts_with(if scelta == "tieni" { "Prova 6," } else { "Prova 4," }), "{}", etichetta_col_fuoco(&p));
                assert_eq!(armato_dal(&ponte), dal, "{scelta}: la scelta non riarma");
                dal = ctrl_invio(&ponte, &p);
            }
            assert_eq!((p.get_armamenti(), armato_dal(&ponte)), (armamenti, dal), "{pulsante} {scelta}: i 600 ms sono quelli del permesso");
            assert!(rx.try_recv().is_err(), "{pulsante} {scelta}: niente concesso");
            // La prova vede davvero un consenso: aperto il permesso, su «Consenti» lo stesso gesto concede.
            tab_fino_a(&p, "Apri");
            tasto(&p, Key::Return);
            passa_il_tempo();
            tasto(&p, Key::RightArrow);
            assert_eq!(etichetta_col_fuoco(&p), "Consenti");
            ctrl_invio(&ponte, &p);
            assert_eq!(rx.try_recv(), Ok(claude_hook::tubo::Decisione::Consenti), "{pulsante} {scelta}");
        }
    }

    /// Mai due menu: Narrator può premere «⋯» sotto il menu del prestito, e viceversa.
    #[test]
    fn mai_due_menu_insieme() {
        let (_spegni, ponte, _pillola, _cartella) = ponte_di_prova();
        let p = con_prestito(&ponte);
        crate::pannello::riempi_menu(&p, &crate::sistema::menu::voci_pannello(false, &[], false));
        let premi = |nome: &str| {
            voce_menu(&p, nome).unwrap_or_else(|| panic!("«{nome}»")).invoke_accessible_default_action();
            passa_il_tempo();
        };
        let aperti = || (menu_aperto(&p), voce_menu(&p, "Impostazioni").is_some());
        premi(IN_PRESTITO);
        assert_eq!((aperti(), etichetta_col_fuoco(&p).as_str()), ((true, false), "Tieni qui"));
        premi("Altre opzioni");
        assert_eq!((aperti(), etichetta_col_fuoco(&p).as_str()), ((false, true), "Impostazioni"));
        premi(IN_PRESTITO);
        assert_eq!((aperti(), etichetta_col_fuoco(&p).as_str()), ((true, false), "Tieni qui"));
        tasto(&p, Key::Escape);
        passa_il_tempo();
        assert_eq!((aperti(), etichetta_col_fuoco(&p).as_str()), ((false, false), IN_PRESTITO));
    }

    /// Sotto la ricerca aperta il prestito che finisce non toglie il fuoco al campo: la quarta lo ha a velo
    /// chiuso.
    #[test]
    fn prestito_finito_sotto_la_ricerca() {
        let (_spegni, ponte, _pillola, _cartella) = ponte_di_prova();
        orologio_chiuso(&ponte, 6);
        ponte.tono_di_prova("prova6", Tono::Guarda);
        let p = apri(&ponte, 1);
        tab_fino_a(&p, "Prova 6,");
        p.invoke_apri_ricerca("".into(), false);
        passa_il_tempo();
        ponte.sposta_modulo("prova4", false);
        passa_il_tempo();
        assert_eq!(etichetta_col_fuoco(&p), "Cerca");
        p.invoke_chiudi_ricerca();
        passa_il_tempo();
        assert!(etichetta_col_fuoco(&p).starts_with("Prova 5,"), "{}", etichetta_col_fuoco(&p));
    }

    /// M3: con un permesso mostrato, riordinare non porta il fuoco su «Consenti» (nemmeno se la carta che
    /// l'aveva finisce sotto la voce) e non tocca i 600 ms.
    #[test]
    fn ordine_non_tocca_i_permessi() {
        use crate::moduli::{AGENTI, CASA, COLLEGAMENTI, MUSICA, PC};
        use slint::platform::Key;
        // La carta che smette di vedersi: nella Griglia sale sotto la voce, nell'Orologio non è più una tessera.
        for (panoramica, nome, id, su) in [(0, "Collegamenti", "collegamenti", true), (1, "PC", "pc", false)] {
            let (_spegni, ponte, _pillola, _cartella) = ponte_di_prova();
            ponte.casa().aggiorna_config(|c| c.claude.collegato = true);
            let p = aperto_su(&ponte, &[&AGENTI, &MUSICA, &CASA, &PC, &COLLEGAMENTI], panoramica);
            let rx = ponte.permesso_di_prova(1, "s1", 10);
            passa_il_tempo();
            assert!(p.get_voce_mostrata(), "la voce si vede");
            let armamenti = p.get_armamenti();
            let prima = p.get_fuoco();
            // Armato a ogni spostamento: un consenso partito per errore non lo ferma la guardia, che conta il
            // tempo vero.
            let sposta = |id: &str, su: bool| {
                ponte.arma_di_prova();
                ponte.sposta_modulo(id, su);
                passa_il_tempo();
                assert!(rx.try_recv().is_err(), "{id}: niente concesso");
            };
            sposta("casa", true);
            assert_eq!(p.get_fuoco(), prima, "resta sulla voce");
            for _ in 0..20 {
                if etichetta_col_fuoco(&p).starts_with(nome) {
                    break;
                }
                tasto(&p, Key::Tab);
            }
            assert!(etichetta_col_fuoco(&p).starts_with(nome), "{}", etichetta_col_fuoco(&p));
            for _ in 0..3 {
                sposta(id, su);
                assert_eq!(etichetta_col_fuoco(&p), "Nega");
            }
            assert_eq!(p.get_armamenti(), armamenti, "nessun riarmo");
        }
    }

    /// Un file che non si legge resta identico, byte per byte; l'ordine vale finché isola è aperta. Lo stesso
    /// spostamento, col file sano, lo scrive.
    #[test]
    fn ordine_con_config_non_letta() {
        for (testo, rovinato) in [("{ rotto", true), ("{}", false)] {
            let cartella = tempfile::tempdir().unwrap();
            let file = cartella.path().join("assistente.json");
            std::fs::write(&file, testo).unwrap();
            // Una cartella al posto della copia: il file rovinato non si può mettere da parte.
            std::fs::create_dir(cartella.path().join("assistente.json.rotto")).unwrap();
            let (spegni, ponte, pillola, arrivati) = crate::ponte::test::ponte_su(cartella.path());
            ponte.usa_registro(crate::moduli::registro::Registro::con_moduli(&[], &crate::moduli::di_f1()));
            ponte.sposta_modulo("casa", true);
            assert_eq!(ponte.registro().ordine_id(), ["casa", "agenti", "pc", "collegamenti"]);
            // Anche con «Tieni qui» (F6, Task 8).
            ponte.registro.borrow_mut().usa_prestito(Some(crate::moduli::panoramica::Prestito { ospite: "collegamenti", cede: "pc" }));
            ponte.prestito_scelto("tieni");
            assert_eq!(ponte.registro().ordine_id(), ["casa", "agenti", "collegamenti", "pc"]);
            // Spento il ponte il servizio finisce i salvataggi e lascia il canale: da lì il file non cambia più.
            drop((spegni, ponte, pillola));
            while arrivati.recv_timeout(std::time::Duration::from_secs(5)).map_err(|e| assert_eq!(e, std::sync::mpsc::RecvTimeoutError::Disconnected)).is_ok() {}
            let dopo = std::fs::read_to_string(&file).unwrap();
            if rovinato {
                assert_eq!(dopo, testo);
            } else {
                let c: casa_core::config::Config = serde_json::from_str(&dopo).unwrap();
                assert_eq!(c.moduli.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), ["casa", "agenti", "collegamenti", "pc"]);
            }
        }
    }

    /// Uno spostamento non avvia né ferma niente, e uno spento resta spento.
    #[test]
    fn ordine_non_avvia_moduli() {
        use crate::moduli::modulo::Modulo;
        use crate::moduli::{Identita, Riassunto, AGENTI, CASA, COLLEGAMENTI, MUSICA, PC};
        use std::cell::RefCell;
        use std::rc::Rc;
        struct Vivo(Rc<RefCell<Vec<&'static str>>>);
        impl Modulo for Vivo {
            fn identita(&self) -> &'static Identita {
                &MUSICA
            }
            fn avvia(&mut self) {
                self.0.borrow_mut().push("avvia");
            }
            fn ferma(&mut self) {
                self.0.borrow_mut().push("ferma");
            }
            fn riassunto(&self, _ora: Instant) -> Riassunto {
                Riassunto::primo_avvio("Prova")
            }
            fn azione(&mut self, _id: &str) -> bool {
                false
            }
        }
        let (_spegni, ponte, _pillola, _cartella) = ponte_di_prova();
        ponte.usa_registro(crate::moduli::registro::Registro::con_moduli(&[], &[&AGENTI, &MUSICA, &CASA, &PC, &COLLEGAMENTI]));
        let fatti = Rc::new(RefCell::new(Vec::new()));
        ponte.usa_modulo_vivo(Box::new(Vivo(fatti.clone())));
        ponte.sposta_modulo("musica", true);
        ponte.sposta_modulo("casa", true);
        assert_eq!(ponte.registro().ordine_id(), ["musica", "casa", "agenti", "pc", "collegamenti"]);
        assert!(fatti.borrow().is_empty(), "{:?}", fatti.borrow());
        ponte.cambia_modulo_attivo("musica", false);
        ponte.sposta_modulo("musica", false);
        assert_eq!(*fatti.borrow(), ["ferma"]);
        assert_eq!(ponte.registro().ordine_id(), ["casa", "agenti", "pc", "collegamenti"]);
        assert_eq!(ponte.righe_ordine.row_data(1).map(|r| (r.id.to_string(), r.acceso)), Some(("musica".to_owned(), false)));
    }

    /// F6: il ricalcolo della misura vale solo se la carta è nella pagina mostrata, e il cambio di
    /// pagina lo accende e lo spegne subito.
    #[test]
    fn misura_solo_nella_pagina_mostrata() {
        use crate::moduli::modulo::Modulo;
        use crate::moduli::{Identita, Riassunto, Tono, MUSICA};
        use slint::platform::Key;
        struct Vivo;
        impl Modulo for Vivo {
            fn identita(&self) -> &'static Identita {
                &MUSICA
            }
            fn avvia(&mut self) {}
            fn ferma(&mut self) {}
            fn riassunto(&self, _ora: Instant) -> Riassunto {
                Riassunto { tono: Tono::Attivo, misura: Some(0.5), ..Riassunto::primo_avvio("Prova") }
            }
            fn azione(&mut self, _id: &str) -> bool {
                false
            }
        }
        let (_spegni, ponte, _pillola, _cartella) = ponte_di_prova();
        let mut moduli = crate::moduli::prove(8);
        moduli.push(&MUSICA);
        ponte.usa_registro(crate::moduli::registro::Registro::con_moduli(&[], &moduli));
        ponte.usa_modulo_vivo(Box::new(Vivo));
        let p = Pannello::new().expect("pannello");
        crate::pannello::collega_fuoco(&p);
        ponte.riempi(&p);
        ponte.pannello_aperto(&p);
        ponte.moduli_aggiorna("musica");
        p.set_aperto(true);
        p.show().expect("pannello mostrato");
        p.window().dispatch_event(slint::platform::WindowEvent::WindowActiveChanged(true));
        assert_eq!(p.get_moduli().row_data(8).map(|m| (m.id.to_string(), m.misura)), Some(("musica".to_owned(), 0.5)));
        assert!(!ponte.sveglia_misura.running(), "la carta è a pagina 2");
        tasto(&p, Key::PageDown);
        assert!(ponte.sveglia_misura.running(), "pagina 2: si vede");
        tasto(&p, Key::PageUp);
        assert!(!ponte.sveglia_misura.running(), "tornando a pagina 1");
    }

    /// G0.3: il ponte scrive nel pannello la divisione dell'Orologio (`dividi_orologio`): le
    /// tessere come indici dei moduli, i compatti col tono, «+N» e «Tutte le app»; e la riscrive
    /// quando un tono cambia.
    #[test]
    fn orologio_scritto_dal_ponte() {
        use crate::moduli::Tono;
        use casa_core::config::{ConfigModulo, Extra};
        let (_spegni, ponte, _pillola, _cartella) = ponte_di_prova();
        let moduli = crate::moduli::prove(8);
        let config = [ConfigModulo { id: "prova2".into(), fissato: false, attivo: true, extra: Extra::new() }];
        ponte.usa_registro(crate::moduli::registro::Registro::con_moduli(&config, &moduli));
        let p = Pannello::new().expect("pannello");
        ponte.riempi(&p);
        ponte.pannello_aperto(&p);
        assert_eq!(p.get_tessere().iter().collect::<Vec<_>>(), [0, 2, 3, 4]);
        assert_eq!((p.get_compatti().row_count(), p.get_tutte_le_app()), (0, true));
        assert_eq!(p.get_tutte_nome(), "Tutte le app, 8 moduli");
        for id in ["prova2", "prova6", "prova7", "prova8"] {
            ponte.tono_di_prova(id, Tono::Attivo);
        }
        let compatti: Vec<(String, String, String, TonoModuloUi)> =
            p.get_compatti().iter().map(|c| (c.id.to_string(), c.nome_breve.to_string(), c.valore.to_string(), c.tono)).collect();
        assert_eq!(
            compatti,
            [
                ("prova2".to_owned(), "Prova 2".to_owned(), "Al lavoro".to_owned(), TonoModuloUi::Attivo),
                ("prova6".to_owned(), "Prova 6".to_owned(), "Al lavoro".to_owned(), TonoModuloUi::Attivo),
                ("prova7".to_owned(), "Prova 7".to_owned(), "Al lavoro".to_owned(), TonoModuloUi::Attivo),
            ]
        );
        assert!(p.get_compatti().iter().all(|c| c.con_pagina));
        assert_eq!(p.get_compatti().row_data(0).map(|c| c.narratore.to_string()).as_deref(), Some("Prova 2, al lavoro, modulo 2 di 8"));
        assert_eq!((p.get_compatti_altri().as_str(), p.get_compatti_altri_nome().as_str()), ("+1", "Un altro modulo ha qualcosa da dire"));
        ponte.tono_di_prova("prova2", Tono::Calmo);
        assert_eq!(p.get_compatti().row_count(), 3);
        assert_eq!(p.get_compatti_altri().as_str(), "", "nessun altro");
    }

    /// Correzione dopo la revisione di G0.3: con la Casa come quinto modulo (senza tessera) e al
    /// lavoro, la sua voce bloccante mostrata non lascia anche il compatto «Casa»; risolta la voce,
    /// il compatto torna. Vale nell'Orologio, dove la voce sta al posto dell'orologio.
    #[test]
    fn voce_mostrata_niente_doppione_dal_ponte() {
        use crate::moduli::Tono;
        let (_spegni, ponte, _pillola, _cartella) = ponte_di_prova();
        let mut moduli = crate::moduli::prove(4);
        moduli.push(&crate::moduli::CASA);
        ponte.usa_registro(crate::moduli::registro::Registro::con_moduli(&[], &moduli));
        ponte.casa().aggiorna_config(|c| c.panoramica = "orologio".into());
        let p = Pannello::new().expect("pannello");
        ponte.riempi(&p);
        ponte.pannello_aperto(&p);
        ponte.tono_di_prova("casa", Tono::Attivo);
        let compatti = |p: &Pannello| p.get_compatti().iter().map(|c| c.id.to_string()).collect::<Vec<_>>();
        assert_eq!(compatti(&p), ["casa"]);
        ponte.metti_voce(voce_bloccante("prova.doppione"), false);
        assert!(compatti(&p).is_empty(), "la Casa sta già nella voce: {:?}", compatti(&p));
        ponte.togli_voce("prova.doppione");
        assert_eq!(compatti(&p), ["casa"], "risolta la voce, torna il compatto");
    }

    /// G0.3, D2: la Griglia mostrata da «Tutte le app» è una Griglia: con 6 moduli la voce che ti
    /// aspetta copre la prima riga («Aspetta»); tornati all'Orologio dalla scheda Panoramica la
    /// copertura sparisce subito.
    #[test]
    fn tutte_le_app_copre_come_la_griglia() {
        use i_slint_backend_testing::ElementHandle;
        let (_spegni, ponte, _pillola, _cartella) = ponte_di_prova();
        ponte.usa_registro(crate::moduli::registro::Registro::con_moduli(&[], &crate::moduli::prove(6)));
        ponte.casa().aggiorna_config(|c| c.panoramica = "orologio".into());
        let p = Pannello::new().expect("pannello");
        ponte.riempi(&p);
        ponte.pannello_aperto(&p);
        // Aperto e mostrato (nel backend di prova): le schede della barra nascono in un `for`.
        p.set_aperto(true);
        p.show().expect("pannello mostrato");
        let parola = |k: usize| p.get_moduli().row_data(k).map(|m| m.parola.to_string()).unwrap_or_default();
        ponte.metti_voce(voce_bloccante("prova.tutte"), false);
        assert_eq!(parola(0), "", "nell'Orologio nessuna tessera è coperta");
        let elemento = |nome: &str| ElementHandle::find_by_accessible_label(&p, nome).next().unwrap_or_else(|| panic!("«{nome}»"));
        elemento("Tutte le app, 6 moduli").invoke_accessible_default_action();
        assert_eq!(p.get_panoramica_mostrata(), 0);
        for k in 0..4 {
            assert_eq!(parola(k), "Aspetta", "carta {k} coperta nella Griglia di «Tutte le app»");
        }
        elemento("Panoramica, scheda 1 di 7").invoke_accessible_default_action();
        assert_eq!(p.get_panoramica_mostrata(), 1);
        assert_eq!(parola(0), "", "di nuovo l'Orologio: scoperta");
    }

    /// La modalità scelta nelle Impostazioni a pannello aperto mette o toglie subito «Tutte le app».
    #[test]
    fn modalita_scelta_cambia_le_schede() {
        let (_spegni, ponte, _pillola, _cartella) = ponte_di_prova();
        ponte.usa_registro(crate::moduli::registro::Registro::con_moduli(&[], &crate::moduli::prove(7)));
        ponte.casa().aggiorna_config(|c| c.panoramica = "orologio".into());
        let p = Pannello::new().expect("pannello");
        ponte.riempi(&p);
        ponte.pannello_aperto(&p);
        let ultima = || p.get_schede().iter().last().map(|s| s.id.to_string()).unwrap_or_default();
        assert_eq!(ultima(), "tutte", "già all'apertura");
        ponte.scegli_panoramica(0);
        assert_eq!(ultima(), "prova6");
        ponte.scegli_panoramica(1);
        assert_eq!(ultima(), "tutte");
    }

    /// I quattro moduli di F1, uguali su ogni sistema: i test che contano le carte per posizione
    /// (su Windows il registro vero ha anche la Musica, G1).
    fn solo_f1() -> crate::moduli::registro::Registro {
        crate::moduli::registro::Registro::con_moduli(&[], &crate::moduli::di_f1())
    }

    fn titolo(p: &Pannello, i: usize) -> String {
        p.get_moduli().row_data(i).map(|m| m.titolo.to_string()).unwrap_or_default()
    }

    /// I riassunti seguono i dati a pannello aperto: la casa (luci), le voci in attesa (livelli) e
    /// le sessioni di Claude.
    #[test]
    fn le_carte_seguono_i_dati() {
        let (_spegni, ponte, _pillola, _cartella) = ponte_di_prova();
        ponte.usa_registro(solo_f1());
        let p = Pannello::new().expect("pannello");
        ponte.riempi(&p);
        ponte.pannello_aperto(&p);
        assert_eq!(titolo(&p, 1), "Luci spente");
        ponte.ricevi(CasaEvento::Dati(Arc::new(menu(vec![], vec![vec![luce("light.a", true), luce("light.b", true)]]))));
        assert_eq!(titolo(&p, 1), "2 luci accese");
        assert_eq!(titolo(&p, 2), "—", "il PC aspetta il primo campione");

        // Una voce bloccante della casa alza la carta (livelli collegati in `attese_cambiate`).
        let voce = crate::attenzione::Voce {
            id: "prova.casa".into(),
            livello: Livello::Bloccante,
            fonte: crate::attenzione::Fonte::Casa,
            titolo: "Prova".into(),
            dettaglio: String::new(),
            pulsanti: vec![],
            creata: Instant::now(),
            permesso: None,
            destinazione: "casa",
            raggruppa_come: None,
        };
        ponte.metti_voce(voce, false);
        assert_eq!(p.get_moduli().row_data(1).map(|m| m.tono), Some(TonoModuloUi::Aspetta));
        assert_eq!(p.get_tono_isola(), TonoModuloUi::Aspetta);
        ponte.togli_voce("prova.casa");
        assert_eq!(p.get_moduli().row_data(1).map(|m| m.tono), Some(TonoModuloUi::Calmo));

        // Claude collegato, una sessione che lavora.
        ponte.casa().aggiorna_config(|c| c.claude.collegato = true);
        ponte.claude_evento(evento("a", TipoEvento::UserPromptSubmit), 1, Instant::now());
        assert_eq!(titolo(&p, 0), "1 al lavoro");
        assert_eq!(p.get_moduli().row_data(0).map(|m| m.tono), Some(TonoModuloUi::Attivo));
    }

    /// Un permesso in attesa di `sessione`, come lo manda Claude Code (il canale non c'è: prova).
    fn chiedi_permesso(ponte: &crate::ponte::Ponte, numero: u64, sessione: &str, sequenza: u64) {
        let e = EventoHook { strumento: Some("Bash".into()), riassunto: Some("npm test".into()), ..evento(sessione, TipoEvento::PermissionRequest) };
        ponte.claude_permesso(numero, e, None, sequenza, Instant::now());
    }

    /// Il pannello aperto con la pagina Agenti viva e Claude collegato.
    fn pagina_agenti_aperta() -> (Pannello, std::rc::Rc<crate::ponte::Ponte>, impl Sized) {
        let (spegni, ponte, pillola, cartella) = ponte_di_prova();
        let p = Pannello::new().expect("pannello");
        ponte.riempi(&p);
        ponte.pannello_aperto(&p);
        ponte.casa().aggiorna_config(|c| c.claude.collegato = true);
        (p, ponte, (spegni, pillola, cartella))
    }

    /// m2: la carta di Agenti dice il permesso come la pagina. Un permesso in attesa: «1 ti aspetta»
    /// col tono Aspetta e senza azione (il permesso si decide nella pagina); tolto, la carta torna
    /// a parlare della sessione.
    #[test]
    fn carta_agenti_segue_i_permessi() {
        let (p, ponte, _tieni) = pagina_agenti_aperta();
        ponte.claude_evento(evento("a", TipoEvento::UserPromptSubmit), 1, Instant::now());
        assert_eq!(titolo(&p, 0), "1 al lavoro");
        chiedi_permesso(&ponte, 9, "a", 2);
        let carta = p.get_moduli().row_data(0).expect("la carta di Agenti");
        assert_eq!(
            (carta.titolo.as_str(), carta.tono, carta.parola.as_str(), carta.sec.as_str(), carta.con_azione),
            ("1 ti aspetta", TonoModuloUi::Aspetta, "Aspetta", "cartella-a: Comando", false)
        );
        // Un altro permesso, di un'altra sessione: la carta conta le sessioni.
        ponte.claude_evento(evento("b", TipoEvento::UserPromptSubmit), 3, Instant::now());
        chiedi_permesso(&ponte, 10, "b", 4);
        let carta = p.get_moduli().row_data(0).expect("la carta di Agenti");
        assert_eq!((carta.titolo.as_str(), carta.sec.as_str()), ("2 ti aspettano", "2 permessi"));
        // «Apri il terminale» non c'è, e se arriva lo stesso (clic su una carta vecchia) non fa nulla.
        portati_davanti_prova();
        ponte.azione_modulo("agenti", crate::moduli::agenti::TERMINALE);
        assert!(portati_davanti_prova().is_empty(), "con un permesso la carta non ha azione");
        // Tolti i permessi la carta torna a parlare delle sessioni.
        ponte.claude_decidi(9, claude_hook::Decisione::Nega, Instant::now());
        assert_eq!(titolo(&p, 0), "1 ti aspetta");
        ponte.claude_decidi(10, claude_hook::Decisione::Nega, Instant::now());
        assert_eq!(titolo(&p, 0), "2 al lavoro");
        assert_eq!(p.get_moduli().row_data(0).map(|m| (m.tono, m.con_azione)), Some((TonoModuloUi::Attivo, true)));
    }

    /// C14(a): il titolo della sintesi della pagina e `r1.fatto` del registro per «agenti» sono lo
    /// stesso testo, per ogni gradino. Il confronto passa dal ponte (la pagina scrive la sintesi, il
    /// registro tiene il riassunto), con in più il testo atteso: non basta che coincidano.
    #[test]
    fn titolo_della_sintesi_e_r1() {
        let (p, ponte, _tieni) = pagina_agenti_aperta();
        let aggiorna = || {
            ponte.moduli_aggiorna("agenti");
            ponte.aggiorna_vista_claude_a(crate::orologio::adesso_unix());
        };
        let titolo_pagina = || p.get_elenco_sintesi().titolo.to_string();
        let r1 = || ponte.registro().r1("agenti").map(|r| r.fatto.clone()).unwrap_or_default();

        // Scollegata.
        ponte.casa().aggiorna_config(|c| c.claude.collegato = false);
        ponte.vista_claude(true);
        aggiorna();
        let mut visti = Vec::new();
        let mut passo = |atteso: &str| {
            aggiorna();
            assert_eq!(titolo_pagina(), atteso, "la sintesi della pagina");
            assert_eq!(r1(), atteso, "r1 del registro");
            visti.push(atteso.to_owned());
        };
        passo("Da collegare");
        // Collegata, nessuna sessione.
        ponte.casa().aggiorna_config(|c| c.claude.collegato = true);
        passo("A riposo");
        // Due al lavoro.
        ponte.claude_evento(evento("a", TipoEvento::UserPromptSubmit), 1, Instant::now());
        ponte.claude_evento(evento("b", TipoEvento::UserPromptSubmit), 2, Instant::now());
        passo("2 al lavoro");
        // Un permesso, poi due (di due sessioni).
        chiedi_permesso(&ponte, 5, "a", 3);
        passo("1 ti aspetta");
        chiedi_permesso(&ponte, 6, "b", 4);
        passo("2 ti aspettano");
        // Due permessi della stessa sessione: la pagina porta una riga sola, la carta conta una sessione.
        ponte.claude_decidi(6, claude_hook::Decisione::Nega, Instant::now());
        chiedi_permesso(&ponte, 7, "a", 5);
        passo("1 ti aspetta");
        assert_eq!(visti.len(), 6);
    }

    /// C14(b): i permessi della pagina, una mappa senza ordine, arrivano alla carta dal più vecchio
    /// (ora della richiesta, poi numero della voce) sempre allo stesso modo.
    #[test]
    fn permessi_dal_piu_vecchio_in_modo_deterministico() {
        use crate::attenzione::DatiPermesso;
        use std::collections::HashMap;
        let dati = |alle| DatiPermesso { alle, ..Default::default() };
        let mappa: HashMap<String, (String, i32, DatiPermesso)> = [
            ("sessione-c", "claude.permesso.10", 100),
            ("sessione-a", "claude.permesso.9", 100),
            ("sessione-d", "claude.permesso.3", 200),
            ("sessione-b", "claude.permesso.12", 50),
        ]
        .into_iter()
        .map(|(sessione, voce, alle)| (sessione.to_owned(), (voce.to_owned(), 0, dati(alle))))
        .collect();
        let ordine = |m: &HashMap<String, (String, i32, DatiPermesso)>| -> Vec<String> {
            crate::ponte::Ponte::permessi_dal_piu_vecchio(m).iter().map(|(i, _)| (*i).to_owned()).collect()
        };
        // Per ora, poi per numero (9 prima di 10: numerico, non alfabetico).
        assert_eq!(ordine(&mappa), ["sessione-b", "sessione-a", "sessione-c", "sessione-d"]);
        for _ in 0..20 {
            let rifatta: HashMap<_, _> = mappa.clone().into_iter().collect();
            assert_eq!(ordine(&rifatta), ordine(&mappa), "stesso ordine a ogni giro");
        }
        assert!(ordine(&HashMap::new()).is_empty());
    }

    /// La carta dei Collegamenti segue l'elenco e i lanci; «Apri {nome}» apre il più usato come il
    /// clic sulla sua card, conta il lancio e chiude il pannello solo se il browser è partito.
    #[test]
    fn carta_dei_collegamenti_apre_il_piu_usato() {
        use std::cell::{Cell, RefCell};
        use std::rc::Rc;
        let (_spegni, ponte, _pillola, _cartella) = ponte_di_prova();
        ponte.usa_registro(solo_f1());
        let p = Pannello::new().expect("pannello");
        ponte.riempi(&p);
        ponte.pannello_aperto(&p);
        assert_eq!((titolo(&p, 3).as_str(), p.get_moduli().row_data(3).map(|m| m.tono)), ("Nessuno", Some(TonoModuloUi::Vuoto)));

        let aperti = Rc::new(RefCell::new(Vec::<String>::new()));
        let a = aperti.clone();
        ponte.su_apri_url(move |url| {
            a.borrow_mut().push(url.to_owned());
            Ok(())
        });
        let chiusure = Rc::new(Cell::new(0));
        let c = chiusure.clone();
        ponte.su_chiudi_pannello(move || c.set(c.get() + 1));
        ponte.casa().aggiorna_config(|c| {
            for (id, nome) in [("nas", "NAS"), ("pve", "Proxmox")] {
                c.collegamenti.push(casa_core::config::Collegamento { id: id.into(), nome: nome.into(), url: format!("https://{id}.esempio.lan/"), ..Default::default() });
            }
        });
        ponte.moduli_aggiorna("collegamenti");
        assert_eq!(titolo(&p, 3), "NAS");
        assert_eq!(p.get_moduli().row_data(3).map(|m| m.narratore.to_string()).as_deref(), Some("Collegamenti, NAS, il più usato di 2, modulo 4 di 4, azione: Apri NAS"));

        // Tutti a zero: il primo. Il bottone apre quello e il pannello si chiude.
        ponte.azione_modulo("collegamenti", crate::moduli::collegamenti::APRI);
        assert_eq!(*aperti.borrow(), ["https://nas.esempio.lan/"]);
        assert_eq!(chiusure.get(), 1);
        assert_eq!(ponte.casa().config().collegamenti[0].lanci, 1);
        // Proxmox con più lanci di NAS (1): diventa il più usato e la carta lo dice.
        ponte.casa().aggiorna_config(|c| c.collegamenti[1].lanci = 5);
        ponte.moduli_aggiorna("collegamenti");
        assert!(p.get_moduli().row_data(3).is_some_and(|m| m.narratore.starts_with("Collegamenti, Proxmox, il più usato di 2")));
        // Il browser non parte: il pannello resta aperto e il conteggio non sale. (Un tocco
        // appena fatto blocca i doppi clic fino alla chiusura: qui il pannello è «chiuso».)
        ponte.pannello_chiuso();
        ponte.su_apri_url(|_| Err("ShellExecuteW: 2".into()));
        ponte.azione_modulo("collegamenti", crate::moduli::collegamenti::APRI);
        assert_eq!(chiusure.get(), 1, "nessuna chiusura se il browser non è partito");
        assert_eq!(ponte.casa().config().collegamenti[1].lanci, 5);
    }

    /// Rimandato di F1 (Task 5): «Aggiungi» della carta dei Collegamenti (senza collegamenti) apre le
    /// Impostazioni, una volta sola. Lo stesso fanno «Modifica» e «Aggiungi un collegamento» della
    /// pagina (`azione-pagina`), e nient'altro (nessun lancio, nessuna chiusura del pannello).
    #[test]
    fn aggiungi_della_carta_apre_le_impostazioni() {
        use crate::moduli::{collegamenti, pagina_collegamenti};
        use std::cell::Cell;
        use std::rc::Rc;
        let (_spegni, ponte, _pillola, _cartella) = ponte_di_prova();
        let aperte = Rc::new(Cell::new(0));
        let a = aperte.clone();
        ponte.su_apri_impostazioni(move || a.set(a.get() + 1));
        let chiusure = Rc::new(Cell::new(0));
        let c = chiusure.clone();
        ponte.su_chiudi_pannello(move || c.set(c.get() + 1));
        ponte.su_apri_url(|_| panic!("nessun collegamento da aprire"));
        ponte.azione_modulo("collegamenti", collegamenti::AGGIUNGI);
        assert_eq!(aperte.get(), 1, "le Impostazioni chieste una volta");
        // Le azioni della pagina Collegamenti portano alle stesse Impostazioni.
        ponte.azione_pagina("collegamenti", pagina_collegamenti::MODIFICA, "");
        ponte.azione_pagina("collegamenti", collegamenti::AGGIUNGI, "");
        assert_eq!(aperte.get(), 3);
        // Un'azione che non è sua non apre nulla.
        ponte.azione_pagina("collegamenti", "collegamenti.boh", "");
        assert_eq!((aperte.get(), chiusure.get()), (3, 0));
    }

    /// Giro grafico, Task 11b: ogni «Impostazioni di …» e ogni invito a collegare chiede alla
    /// finestra la sezione *e* il campo giusti: la casa e i collegamenti l'«Aggiungi», Claude il
    /// collegamento (carta e pagina, anche «Impostazioni di Claude» della pagina da aggiornare), la
    /// chiave la sua casella.
    #[test]
    fn impostazioni_di_chiedono_il_punto_giusto() {
        use crate::finestra_impostazioni::{punto_in_attesa, PUNTO_CASA, PUNTO_CHIAVE, PUNTO_CLAUDE, PUNTO_COLLEGAMENTI};
        use crate::moduli::{agenti, collegamenti, pagina_agenti, pagina_collegamenti};
        let (_spegni, ponte, _pillola, _cartella) = ponte_di_prova();
        ponte.su_apri_impostazioni(|| {});
        let chiesto = |f: &dyn Fn()| {
            f();
            punto_in_attesa()
        };
        assert_eq!(chiesto(&|| ponte.azione_modulo("casa", casa::IMPOSTAZIONI)), Some(PUNTO_CASA));
        assert_eq!(chiesto(&|| ponte.azione_modulo("casa", casa::COLLEGA)), Some(PUNTO_CASA));
        assert_eq!(chiesto(&|| ponte.azione_pagina("casa", casa::IMPOSTAZIONI, "")), Some(PUNTO_CASA));
        assert_eq!(chiesto(&|| ponte.azione_modulo("agenti", agenti::COLLEGA)), Some(PUNTO_CLAUDE));
        assert_eq!(chiesto(&|| ponte.azione_pagina("agenti", agenti::COLLEGA, "")), Some(PUNTO_CLAUDE));
        assert_eq!(chiesto(&|| ponte.azione_pagina("agenti", pagina_agenti::CHIAVE, "")), Some(PUNTO_CHIAVE));
        assert_eq!(chiesto(&|| ponte.azione_modulo("collegamenti", collegamenti::AGGIUNGI)), Some(PUNTO_COLLEGAMENTI));
        assert_eq!(chiesto(&|| ponte.azione_pagina("collegamenti", pagina_collegamenti::MODIFICA, "")), Some(PUNTO_COLLEGAMENTI));
        assert_eq!(chiesto(&|| ponte.azione_pagina("collegamenti", collegamenti::AGGIUNGI, "")), Some(PUNTO_COLLEGAMENTI));
    }

    fn evento(id: &str, tipo: TipoEvento) -> EventoHook {
        EventoHook { sessione: id.into(), tipo, cartella: format!("cartella-{id}"), strumento: None, notifica: None, errore: None, riassunto: None }
    }

    /// I bottoni delle carte arrivano ai comandi di sempre: «Spegni tutte» un comando per luce
    /// accesa (al servizio finto: nessuna casa vera), «Apri il terminale» la stessa funzione del
    /// clic su una riga della vista Agenti, sulla sessione di cui la carta parla.
    #[test]
    fn azioni_portano_al_loro_comando() {
        let (_spegni, ponte, _pillola, _cartella) = ponte_di_prova();
        ponte.ricevi(CasaEvento::Dati(Arc::new(menu(
            vec![],
            vec![vec![luce("light.a", true), luce("light.b", false), luce("light.c", true)]],
        ))));
        // Il clic arriva passata la guardia del pulsante appena nato (revisione finale di F3, I1:
        // «Spegni tutte» è appena comparso sulla carta coi dati nuovi).
        ponte.azione_modulo_alle("casa", casa::SPEGNI, ponte.azione_casa_dal.get());
        let numeri: Vec<Option<u64>> = ["light.a", "light.b", "light.c"].iter().map(|id| ponte.ottimismo.borrow().numero(id)).collect();
        assert!(numeri[0].is_some() && numeri[2].is_some(), "un comando per ogni luce accesa: {numeri:?}");
        assert_ne!(numeri[0], numeri[2]);
        assert!(numeri[1].is_none(), "la luce spenta non riceve comandi");

        portati_davanti_prova();
        ponte.claude_evento(evento("a", TipoEvento::UserPromptSubmit), 1, Instant::now());
        ponte.claude_evento(evento("b", TipoEvento::UserPromptSubmit), 2, Instant::now());
        let catena = |n: u32| vec![(n, "claude.exe".to_owned()), (3, "WindowsTerminal.exe".to_owned())];
        ponte.claude_imposta_catena("a", catena(5));
        ponte.claude_imposta_catena("b", catena(6));
        portati_davanti_prova();
        ponte.azione_modulo("agenti", crate::moduli::agenti::TERMINALE);
        let dalla_carta = portati_davanti_prova();
        assert_eq!(dalla_carta, vec![catena(6)], "la sessione più recente che lavora");
        ponte.claude_apri_terminale(&crate::claude::id_sessione("b"));
        assert_eq!(portati_davanti_prova(), dalla_carta, "come il clic sulla riga");
        // Nessuna sessione: niente.
        ponte.claude_evento(evento("a", TipoEvento::SessionEnd), 3, Instant::now());
        ponte.claude_evento(evento("b", TipoEvento::SessionEnd), 4, Instant::now());
        ponte.azione_modulo("agenti", crate::moduli::agenti::TERMINALE);
        assert!(portati_davanti_prova().is_empty());
    }

    /// Le azioni della pagina Agenti (ridisegno F2, Task 6): «Apri il terminale» della riga è la
    /// stessa funzione della carta, sulla sessione della riga. Dal Task 7 la riga col permesso non
    /// ha più un'azione: il suo dettaglio è il permesso stesso (proprio quello della sua sessione,
    /// anche con un'altra voce davanti nelle attese), col fuoco su «Nega» e «Consenti» riarmato.
    #[test]
    fn azioni_della_pagina_agenti() {
        use crate::moduli::agenti;
        let (_spegni, ponte, _pillola, _cartella) = ponte_di_prova();
        let p = Pannello::new().expect("pannello");
        ponte.riempi(&p);
        ponte.pannello_aperto(&p);
        ponte.claude_evento(evento("a", TipoEvento::UserPromptSubmit), 1, Instant::now());
        ponte.claude_evento(evento("b", TipoEvento::UserPromptSubmit), 2, Instant::now());
        let catena = |n: u32| vec![(n, "claude.exe".to_owned()), (3, "WindowsTerminal.exe".to_owned())];
        ponte.claude_imposta_catena("a", catena(5));
        portati_davanti_prova();
        ponte.azione_pagina("agenti", agenti::TERMINALE, &crate::claude::id_sessione("a"));
        assert_eq!(portati_davanti_prova(), vec![catena(5)], "il terminale della riga");

        p.set_vista("agenti".into());
        // Un permesso di «b», dietro una voce bloccante della casa.
        ponte.metti_voce(
            crate::attenzione::Voce {
                id: "prova.casa".into(),
                livello: Livello::Bloccante,
                fonte: crate::attenzione::Fonte::Casa,
                titolo: "Prova".into(),
                dettaglio: String::new(),
                pulsanti: vec![],
                // Più recente del permesso: gli sta davanti nella Coda.
                creata: Instant::now() + std::time::Duration::from_secs(60),
                permesso: None,
                destinazione: "casa",
                raggruppa_come: None,
            },
            false,
        );
        let e = EventoHook { strumento: Some("Bash".into()), riassunto: Some("npm test".into()), ..evento("b", TipoEvento::PermissionRequest) };
        ponte.claude_permesso(9, e, None, 3, Instant::now());
        let indice = crate::pannello::indice_voce(&p.get_attese(), &crate::claude::id_voce_permesso(9));
        assert!(indice > 0, "il permesso non è la prima voce: «0» mostrerebbe la voce della casa");
        // La strada vera, da tastiera: la riga di «b» scelta, → nel permesso del dettaglio. Il
        // pannello è mostrato (le parti dentro `if` esistono).
        // Prima che la pagina mostri le righe: la scelta può già stare sulla riga di «b».
        let armamenti = p.get_armamenti();
        ponte.casa().aggiorna_config(|c| c.claude.collegato = true);
        ponte.vista_claude(true);
        p.set_aperto(true);
        p.show().expect("pannello mostrato nel backend di prova");
        p.window().dispatch_event(slint::platform::WindowEvent::WindowActiveChanged(true));
        p.global::<crate::Fuochi>().set_pronti(true);
        let righe = p.get_elenco_righe();
        let riga_b = (0..righe.row_count()).position(|i| righe.row_data(i).is_some_and(|r| r.id == crate::claude::id_sessione("b"))).expect("la riga di «b»");
        let r = righe.row_data(riga_b).expect("la riga");
        assert_eq!((r.azione_id.as_str(), r.voce.to_string()), ("", crate::claude::id_voce_permesso(9)), "nessuna azione: il dettaglio è il permesso");
        p.set_elenco_fuoco(riga_b as i32);
        tasto(&p, slint::platform::Key::RightArrow);
        slint::platform::update_timers_and_animations();
        assert_eq!(p.get_vista().as_str(), "agenti", "si resta nella pagina");
        // È proprio il permesso di «b» (il suo comando), non la voce della casa davanti a lui, e il
        // fuoco è su «Nega». Il gruppo del permesso dice a Narrator il comando e la sessione.
        let permesso = ElementHandle::find_by_element_id(&p, "Permesso::riquadro").next().is_some();
        assert!(permesso, "il permesso è nel dettaglio");
        let gruppo = ElementHandle::find_by_element_type_name(&p, "Permesso").next().expect("il componente");
        let detto = gruppo.accessible_description().unwrap_or_default().to_string();
        assert!(detto.starts_with("npm test\n"), "il comando di «b», non la voce della casa: {detto:?}");
        assert_eq!(etichetta_col_fuoco(&p), "Nega");
        assert!(p.get_armamenti() > armamenti, "la scelta arrivata sul permesso riarma «Consenti»");
    }

    /// Review Focus 5 (ridisegno F3, Task 4a): una carta senza azione non si riscrive se nulla
    /// cambia. L'icona dell'azione di una carta senza azione era un'`Image` vuota, che in Slint non
    /// è mai uguale a se stessa: la riga sembrava sempre cambiata e `aggiorna_modello` la
    /// riscriveva a ogni `moduli_scrivi`. Vale con carte senza azione e con una carta con l'azione.
    #[test]
    fn carta_senza_azione_non_si_riscrive_se_nulla_cambia() {
        use crate::ponte::RIGHE_SCRITTE;
        let (_spegni, ponte, _pillola, _cartella) = ponte_di_prova();
        let p = Pannello::new().expect("pannello");
        ponte.riempi(&p);
        ponte.pannello_aperto(&p);
        let senza_azione = || p.get_moduli().iter().filter(|m| !m.con_azione).count();
        assert!(senza_azione() >= 2, "alla partenza più carte senza azione");
        let righe = || RIGHE_SCRITTE.with(|c| c.get());
        // Nessuna carta ha un'immagine vuota in mano: quella dell'azione è «nessuna».
        let prima = righe();
        ponte.moduli_scrivi();
        ponte.moduli_scrivi();
        assert_eq!(righe(), prima, "carte senza azione: nessuna riga riscritta");
        // Con una carta che ha l'azione («Spegni tutte») e le altre senza, ancora nulla.
        ponte.ricevi(CasaEvento::Dati(Arc::new(menu(vec![], vec![vec![luce("light.a", true)]]))));
        assert!(p.get_moduli().iter().any(|m| m.con_azione), "una carta con l'azione");
        let prima = righe();
        ponte.moduli_scrivi();
        ponte.moduli_scrivi();
        assert_eq!(righe(), prima, "con un'azione e le altre senza: nessuna riga riscritta");
    }

    /// Giro di correzione 2 (N5): in modalità Orologio il riassunto passa da `per_tessera` prima di
    /// arrivare al registro (testi misurati col bottone, sempre in vista); in Griglia no; e il cambio
    /// di modalità riscrive le carte. La riga intera per Narrator resta.
    #[test]
    fn la_modalita_orologio_misura_i_testi_col_bottone() {
        let (_spegni, ponte, _pillola, _cartella) = ponte_di_prova();
        let p = Pannello::new().expect("pannello");
        ponte.riempi(&p);
        ponte.pannello_aperto(&p);
        let carta = || {
            let c = p.get_moduli().iter().find(|m| m.id == "casa").expect("la carta Casa");
            (c.titolo.to_string(), c.sec.to_string(), c.narratore.to_string())
        };
        ponte.ricevi(CasaEvento::Stato(StatoConnessione::Errore("timeout".into())));
        let (titolo, sec, _) = carta();
        assert_eq!(titolo, "Non raggiungibile", "in Griglia la frase intera");
        assert_eq!(sec, "da poco");
        // Passando all'Orologio le carte si riscrivono con i testi della tessera.
        ponte.casa().aggiorna_config(|c| c.panoramica = "griglia".into());
        ponte.scegli_panoramica(1);
        let (titolo, sec, narratore) = carta();
        assert_eq!(titolo, "Fermo", "nella tessera il bottone è sempre in vista: parola breve");
        assert_eq!(sec, "da poco");
        assert!(narratore.contains("Casa non raggiungibile"), "Narrator ha la riga intera: {narratore}");
        // E di nuovo la Griglia.
        ponte.scegli_panoramica(0);
        assert_eq!(carta().0, "Non raggiungibile");
    }

    /// Giro di correzione 1 del Task 4b: a pannello aperto, passando da scollegata a in connessione
    /// (casa-core riprova a ogni tentativo) coi dati di prima, la carta di Casa tiene «Scollegata»
    /// e «Riprova»: il pulsante non compare e sparisce sotto il puntatore.
    #[test]
    fn la_carta_casa_tiene_riprova_durante_la_riconnessione() {
        let (_spegni, ponte, _pillola, _cartella) = ponte_di_prova();
        let p = Pannello::new().expect("pannello");
        ponte.riempi(&p);
        ponte.pannello_aperto(&p);
        let carta = || {
            let c = p.get_moduli().iter().find(|m| m.id == "casa").expect("la carta Casa");
            (c.titolo.to_string(), c.con_azione, c.azione_id.to_string())
        };
        let attesa = ("Non raggiungibile".to_owned(), true, casa::RIPROVA.to_owned());
        for stato in [
            StatoConnessione::Errore("timeout".into()),
            StatoConnessione::InConnessione,
            StatoConnessione::Errore("timeout".into()),
            StatoConnessione::InConnessione,
        ] {
            ponte.ricevi(CasaEvento::Stato(stato.clone()));
            assert_eq!(carta(), attesa, "{stato:?}");
        }
    }

    /// A pannello chiuso un evento della casa non tocca il registro né scrive `modello_moduli`;
    /// all'apertura il riassunto si rifà coi dati di adesso, una volta.
    #[test]
    fn da_chiuso_non_si_ricalcola() {
        let (_spegni, ponte, _pillola, _cartella) = ponte_di_prova();
        ponte.usa_registro(solo_f1());
        let p = Pannello::new().expect("pannello");
        ponte.riempi(&p);
        ponte.pannello_aperto(&p);
        assert_eq!(titolo(&p, 1), "Luci spente");
        ponte.pannello_chiuso();
        let scritte = crate::ponte::RIGHE_SCRITTE.with(|c| c.get());
        for accese in [1, 3] {
            let luci = (0..accese).map(|i| luce(&format!("light.l{i}"), true)).collect();
            ponte.ricevi(CasaEvento::Dati(Arc::new(menu(vec![], vec![luci]))));
        }
        assert!(ponte.moduli_vecchi.get(), "da rifare all'apertura");
        assert_eq!(ponte.modello_moduli.row_data(1).map(|m| m.titolo.to_string()).as_deref(), Some("Luci spente"), "modello fermo");
        // Il titolo uguale non basta (un modello riscritto con gli stessi valori passerebbe): le
        // scritture vere di `aggiorna_modello` in questo thread sono ferme.
        assert_eq!(crate::ponte::RIGHE_SCRITTE.with(|c| c.get()), scritte, "nessuna riga scritta a pannello chiuso");
        assert_eq!(ponte.registro().nome_narrator(1), "Casa, Luci spente, Nessun sensore, modulo 2 di 4", "registro fermo");
        ponte.ricevi(CasaEvento::Stato(StatoConnessione::Connesso));
        // Riapertura: i dati di adesso (l'ultimo), una volta sola.
        let p = Pannello::new().expect("pannello");
        ponte.riempi(&p);
        assert_eq!(titolo(&p, 1), "3 luci accese");
        assert!(!ponte.moduli_vecchi.get(), "rifatti: niente più da rifare");
    }

    /// Da capo a fondo: un `assistente.json` di prima con l'id `claude` arriva al registro e al
    /// dock come `agenti`, nel suo posto (Review Focus 4).
    #[test]
    fn configurazione_con_claude_arriva_al_dock() {
        let config = r#"{ "moduli": [ { "id": "collegamenti" }, { "id": "claude", "fissato": false } ] }"#;
        let (_spegni, ponte, _pillola, _cartella) = ponte_di_prova_con(Some(config));
        let ordine: Vec<&str> = ponte.registro().ordine().iter().map(|m| m.id).collect();
        // G1 e G2.3: il Focus (ovunque) e su Windows la Musica, che il file di prima non nomina,
        // entrano subito dopo Agenti.
        let atteso: &[&str] = if cfg!(windows) {
            &["collegamenti", "agenda", "mail", "agenti", "focus", "musica", "casa", "pc"]
        } else {
            &["collegamenti", "agenti", "focus", "casa", "pc"]
        };
        assert_eq!(ordine, atteso);
        let p = Pannello::new().expect("pannello");
        ponte.moduli_nel_pannello(&p);
        let schede: Vec<String> = p.get_schede().iter().map(|v| v.id.to_string()).collect();
        // Le schede sono dei moduli con una pagina: Musica e Mail no, il Focus sì (C8, G2.5).
        let con_pagina: Vec<&str> = std::iter::once("panoramica").chain(atteso.iter().copied().filter(|m| !matches!(*m, "musica" | "mail"))).collect();
        assert_eq!(schede, con_pagina);
        let carte: Vec<String> = p.get_moduli().iter().map(|m| m.id.to_string()).collect();
        assert_eq!(carte, atteso);
    }

    /// Le schede si riscrivono solo se cambiano: due chiamate di fila senza cambi non toccano
    /// nulla; un cambio di vista tocca solo le due schede che cambiano larghezza e quelle che si
    /// spostano; un tono alzato da una voce cambia segno e nome della sua scheda.
    #[test]
    fn schede_riscritte_solo_se_cambiano() {
        let (_spegni, ponte, _pillola, _cartella) = ponte_di_prova();
        ponte.usa_registro(solo_f1());
        let p = Pannello::new().expect("pannello");
        ponte.moduli_nel_pannello(&p);
        assert_eq!(p.get_schede().row_count(), 5);
        assert_eq!(ponte.scrivi_schede(&p), 0, "già scritte da `moduli_nel_pannello`");
        assert_eq!(ponte.scrivi_schede(&p), 0, "di nuovo: nulla");

        p.set_vista("casa".into());
        assert!(ponte.scrivi_schede(&p) > 0, "la vista cambia la geometria");
        assert_eq!(ponte.scrivi_schede(&p), 0);
        let larghezze: Vec<f32> = p.get_schede().iter().map(|s| s.larghezza).collect();
        assert!(larghezze[2] > 36.0 && larghezze[0] == 36.0, "Casa larga, Panoramica 36: {larghezze:?}");

        *ponte.pannello.borrow_mut() = p.as_weak();
        assert!(ponte.registro.borrow_mut().livelli_voci(&[("agenti", Livello::Bloccante)]));
        ponte.moduli_scrivi();
        let agenti = p.get_schede().row_data(1).expect("scheda Agenti");
        assert_eq!((agenti.segno, agenti.narratore.as_str()), (1, "Agenti, ti aspetta, scheda 2 di 5"));
        assert_eq!(ponte.scrivi_schede(&p), 0, "scritte una volta sola");
    }

    /// Un riassunto della casa con l'azione «Chiudi» (garage), delicata o no.
    fn riassunto_garage(delicata: bool) -> crate::moduli::Riassunto {
        use crate::moduli::{Azione, Tono, R1};
        crate::moduli::Riassunto {
            tono: Tono::Calmo,
            titolo: "Garage".into(),
            titolo_intero: None,
            titolo_numerico: false,
            sec: String::new(),
            sec_intera: String::new(),
            azione: Some(Azione { id: "garage.chiudi", testo: "Chiudi".into(), icona: "luce", delicata }),
            r1: R1::default(),
            misura: None,
        }
    }

    /// Ridisegno F5, Task 6: la guardia sta in Rust. Il «completato» dell'interfaccia esegue solo
    /// se la pressione dura da 4 s (col margine del timer), sullo stesso elemento, una volta.
    #[test]
    fn tieni_completato_esegue_solo_dopo_4_s() {
        let (_spegni, ponte, _pillola, _cartella) = ponte_di_prova();
        assert!(ponte.moduli_accetta("casa", riassunto_garage(true)));
        let t = Instant::now();
        let s = std::time::Duration::from_millis;
        // Senza pressione un «completato» finto non fa nulla.
        assert_eq!(ponte.tieni_completato("casa", "garage.chiudi", t + s(9000)), Esito::Rifiutata);
        // A 3,95 s: rifiutato (Rust vuole 4 s pieni), e la pressione è consumata.
        ponte.tieni_premuto("casa", "garage.chiudi", t);
        assert_eq!(ponte.tieni_completato("casa", "garage.chiudi", t + s(3950)), Esito::Rifiutata);
        assert_eq!(ponte.tieni_completato("casa", "garage.chiudi", t + s(5000)), Esito::Rifiutata, "consumata dal rifiuto");
        // A 4 s: la guardia dice sì, una sola volta. Oggi nessun modulo ha un esecutore per
        // l'azione di prova: l'esito lo dice, non finge di aver eseguito.
        ponte.tieni_premuto("casa", "garage.chiudi", t);
        assert_eq!(ponte.tieni_completato("casa", "garage.chiudi", t + s(4000)), Esito::SenzaEsecutore);
        assert_eq!(ponte.tieni_completato("casa", "garage.chiudi", t + s(6000)), Esito::Rifiutata);
        // Un altro elemento, o un rilascio, non conferma.
        ponte.tieni_premuto("casa", "garage.chiudi", t);
        assert_eq!(ponte.tieni_completato("casa", "cancello.apri", t + s(5000)), Esito::Rifiutata);
        ponte.tieni_premuto("casa", "garage.chiudi", t);
        ponte.tieni_rilasciato();
        assert_eq!(ponte.tieni_completato("casa", "garage.chiudi", t + s(5000)), Esito::Rifiutata);
    }

    /// Lo stato dell'elemento cambia durante la pressione (il garage non ha più l'azione, o non è
    /// più delicata): la pressione si annulla e nulla si esegue, anche con 4 s passati.
    #[test]
    fn tieni_su_azione_cambiata_non_esegue() {
        let (_spegni, ponte, _pillola, _cartella) = ponte_di_prova();
        let s = std::time::Duration::from_millis;
        assert!(ponte.moduli_accetta("casa", riassunto_garage(true)));
        let t = Instant::now();
        ponte.tieni_premuto("casa", "garage.chiudi", t);
        assert!(ponte.moduli_accetta("casa", riassunto_garage(false)));
        ponte.moduli_scrivi();
        assert_eq!(ponte.delicata.borrow().premuto(), None, "la scrittura delle carte annulla la pressione");
        assert_eq!(ponte.tieni_completato("casa", "garage.chiudi", t + s(5000)), Esito::Rifiutata);
        // Anche senza la scrittura delle carte il registro è la seconda guardia.
        ponte.tieni_premuto("casa", "garage.chiudi", t);
        assert_eq!(ponte.tieni_completato("casa", "garage.chiudi", t + s(5000)), Esito::Rifiutata, "l'azione non è più delicata");
    }

    // ─── Garage, cancelli e serrature nella Casa (ridisegno F5, Task 7) ───

    use crate::ponte::test::{cover, garage, non_disponibile, ponte_di_prova_con_ascoltatore, serratura_in, Spegni};
    use crate::ponte::Ponte;
    use casa_core::eventi::Ascoltatore;
    use std::rc::Rc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    const GARAGE: &str = "cover.garage";
    const CHIUDI: &str = "cover.garage/chiudi";
    const APRI: &str = "cover.garage/apri";

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    /// Un ponte con la casa connessa e `entita` nella stanza; il servizio non si connette e ogni
    /// comando che gli arriva è un esito: si contano (quanti comandi sono partiti).
    fn ponte_con(entita: Vec<casa_core::types::AppEntity>) -> (Spegni, Rc<Ponte>, Arc<AtomicUsize>, tempfile::TempDir) {
        let esiti = Arc::new(AtomicUsize::new(0));
        let conta = esiti.clone();
        let ascolta: Ascoltatore = Arc::new(move |e| {
            if matches!(e, CasaEvento::Esito { .. }) {
                conta.fetch_add(1, Ordering::SeqCst);
            }
        });
        let (spegni, ponte, _pillola, cartella) = ponte_di_prova_con_ascoltatore(None, ascolta);
        ponte.ricevi(CasaEvento::Dati(Arc::new(menu(vec![], vec![entita]))));
        (spegni, ponte, esiti, cartella)
    }

    fn aspetta_esiti(esiti: &AtomicUsize, quanti: usize) {
        let fine = Instant::now() + Duration::from_secs(5);
        while esiti.load(Ordering::SeqCst) < quanti {
            assert!(Instant::now() < fine, "il servizio non ha risposto");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// Passa il tempo che basta perché un comando sbagliato, se partito, arrivi al servizio.
    fn dai_tempo() {
        std::thread::sleep(Duration::from_millis(200));
    }

    /// Pressione, 4 s, completato → una chiamata `cover.close_cover` con quell'`entity_id`; prima dei
    /// 4 s nessuna chiamata, e un secondo completato per la stessa pressione non ne fa un'altra.
    #[test]
    fn garage_si_chiude_dopo_4_s() {
        let (_s, ponte, esiti, _c) = ponte_con(vec![garage(GARAGE, "open")]);
        let t = Instant::now();
        ponte.tieni_premuto("casa", CHIUDI, t);
        assert_eq!(ponte.tieni_completato("casa", CHIUDI, t + ms(3950)), Esito::Rifiutata, "a 3,95 s la guardia dice no");
        dai_tempo();
        assert_eq!(esiti.load(Ordering::SeqCst), 0, "prima dei 4 s nessuna chiamata");
        assert!(ponte.comandi_delicati.borrow().is_empty());
        ponte.tieni_premuto("casa", CHIUDI, t);
        assert_eq!(ponte.tieni_completato("casa", CHIUDI, t + ms(4000)), Esito::Eseguita);
        aspetta_esiti(&esiti, 1);
        assert_eq!(*ponte.comandi_delicati.borrow(), [(GARAGE.to_owned(), "cover", "close_cover")]);
        // Una sola chiamata per pressione: il «completato» ripetuto non ne manda un'altra.
        assert_eq!(ponte.tieni_completato("casa", CHIUDI, t + ms(6000)), Esito::Rifiutata);
        dai_tempo();
        assert_eq!(esiti.load(Ordering::SeqCst), 1);
    }

    /// Un campione del PC (un riassunto che cambia) arriva durante la pressione di una card di
    /// Casa: la pressione non cade e a 4 s il comando parte, una volta sola.
    #[test]
    fn campione_del_pc_non_annulla_la_pressione_di_casa() {
        let (_s, ponte, esiti, _c) = ponte_con(vec![garage(GARAGE, "open")]);
        let t = Instant::now();
        ponte.tieni_premuto("casa", CHIUDI, t);
        for titolo in ["12 %", "15 %", "9 %"] {
            let mut r = crate::moduli::pc::riassunto(None);
            r.titolo = titolo.into();
            assert!(ponte.moduli_accetta("pc", r), "il riassunto del PC è cambiato");
            ponte.moduli_scrivi();
            assert_eq!(ponte.delicata.borrow().premuto(), Some("casa/cover.garage/chiudi"), "il campione non annulla");
        }
        assert_eq!(ponte.tieni_completato("casa", CHIUDI, t + ms(4000)), Esito::Eseguita);
        aspetta_esiti(&esiti, 1);
        assert_eq!(*ponte.comandi_delicati.borrow(), [(GARAGE.to_owned(), "cover", "close_cover")]);
        assert_eq!(ponte.tieni_completato("casa", CHIUDI, t + ms(6000)), Esito::Rifiutata);
        dai_tempo();
        assert_eq!(esiti.load(Ordering::SeqCst), 1, "un solo comando");
    }

    /// Con i campioni del PC in corso, la card di Casa cade ancora se l'entità cambia verbo (via
    /// `delicata_dopo_dati`) e non parte mai il verbo opposto.
    #[test]
    fn campione_del_pc_e_stato_cambiato_la_pressione_cade() {
        let (_s, ponte, esiti, _c) = ponte_con(vec![garage(GARAGE, "open")]);
        let t = Instant::now();
        ponte.tieni_premuto("casa", CHIUDI, t);
        ponte.moduli_scrivi();
        ponte.ricevi(CasaEvento::Dati(Arc::new(menu(vec![], vec![vec![garage(GARAGE, "closed")]]))));
        assert_eq!(ponte.delicata.borrow().premuto(), None);
        ponte.moduli_scrivi();
        for azione in [CHIUDI, APRI] {
            assert_eq!(ponte.tieni_completato("casa", azione, t + ms(4000)), Esito::Rifiutata, "{azione}");
        }
        dai_tempo();
        assert_eq!(esiti.load(Ordering::SeqCst), 0);
        assert!(ponte.comandi_delicati.borrow().is_empty());
    }

    /// Una carta di MODULO delicata che sparisce dal registro annulla ancora la pressione, anche
    /// quando la scrittura è causata da un campione del PC.
    #[test]
    fn carta_di_modulo_sparita_annulla_ancora_con_campione_del_pc() {
        let (_spegni, ponte, _pillola, _cartella) = ponte_di_prova();
        assert!(ponte.moduli_accetta("casa", riassunto_garage(true)));
        let t = Instant::now();
        ponte.tieni_premuto("casa", "garage.chiudi", t);
        assert_eq!(ponte.delicata.borrow().premuto(), Some("casa/garage.chiudi"));
        assert!(ponte.moduli_accetta("casa", riassunto_garage(false)));
        let mut r = crate::moduli::pc::riassunto(None);
        r.titolo = "33 %".into();
        assert!(ponte.moduli_accetta("pc", r));
        ponte.moduli_scrivi();
        assert_eq!(ponte.delicata.borrow().premuto(), None);
    }

    /// Chiuso: «Apri» chiama `cover.open_cover`; la serratura `lock.unlock` / `lock.lock`, mai `lock.open`.
    #[test]
    fn i_servizi_giusti_per_ogni_entita() {
        let (_s, ponte, esiti, _c) = ponte_con(vec![
            garage(GARAGE, "closed"),
            cover("cover.cancello", Some("gate"), "open"),
            serratura_in("lock.porta", "locked"),
            serratura_in("lock.cantina", "unlocked"),
        ]);
        let t = Instant::now();
        for (azione, atteso) in [
            ("cover.garage/apri", ("cover.garage", "cover", "open_cover")),
            ("cover.cancello/chiudi", ("cover.cancello", "cover", "close_cover")),
            ("lock.porta/apri", ("lock.porta", "lock", "unlock")),
            ("lock.cantina/chiudi", ("lock.cantina", "lock", "lock")),
        ] {
            ponte.tieni_premuto("casa", azione, t);
            assert_eq!(ponte.tieni_completato("casa", azione, t + ms(4000)), Esito::Eseguita, "{azione}");
            let fatto = ponte.comandi_delicati.borrow().last().cloned().expect("un comando");
            assert_eq!((fatto.0.as_str(), fatto.1, fatto.2), atteso, "{azione}");
        }
        aspetta_esiti(&esiti, 4);
        assert!(ponte.comandi_delicati.borrow().iter().all(|(_, _, servizio)| *servizio != "open"), "mai lock.open");
    }

    /// Review Focus 4: durante la pressione lo stato passa da «open» a «closing» (HA ha già chiuso):
    /// la pressione si annulla (`annulla_se`), nessuna chiamata, nemmeno a 4 s.
    #[test]
    fn garage_cambiato_durante_la_pressione() {
        let (_s, ponte, esiti, _c) = ponte_con(vec![garage(GARAGE, "open")]);
        let t = Instant::now();
        ponte.tieni_premuto("casa", CHIUDI, t);
        assert_eq!(ponte.delicata.borrow().premuto(), Some("casa/cover.garage/chiudi"));
        ponte.ricevi(CasaEvento::Dati(Arc::new(menu(vec![], vec![vec![garage(GARAGE, "closing")]]))));
        assert_eq!(ponte.delicata.borrow().premuto(), None, "il cambio di stato annulla la pressione");
        assert_eq!(ponte.tieni_completato("casa", CHIUDI, t + ms(4000)), Esito::Rifiutata);
        dai_tempo();
        assert_eq!(esiti.load(Ordering::SeqCst), 0, "nessuna chiamata");
        assert!(ponte.comandi_delicati.borrow().is_empty());
    }

    /// Una pressione cominciata su «Chiudi» non finisce mai su «Apri»: se il garage è già chiuso
    /// (stato cambiato da HA o dall'esterno) l'id vecchio non vale, e nemmeno l'id nuovo senza una
    /// pressione nuova; il comando contrario non parte.
    #[test]
    fn chiudi_non_diventa_apri() {
        let (_s, ponte, esiti, _c) = ponte_con(vec![garage(GARAGE, "open")]);
        let t = Instant::now();
        ponte.tieni_premuto("casa", CHIUDI, t);
        ponte.ricevi(CasaEvento::Dati(Arc::new(menu(vec![], vec![vec![garage(GARAGE, "closed")]]))));
        assert_eq!(ponte.delicata.borrow().premuto(), None, "ora il verbo è «Apri»: la pressione su «Chiudi» è annullata");
        for azione in [CHIUDI, APRI] {
            assert_eq!(ponte.tieni_completato("casa", azione, t + ms(4000)), Esito::Rifiutata, "{azione}");
        }
        // Anche se la pressione fosse rimasta (nessun evento di dati: lo stato cambia solo nel
        // menu), la seconda guardia rilegge lo stato vero: «chiudi» non vale su un garage chiuso.
        ponte.tieni_premuto("casa", CHIUDI, t);
        assert_eq!(ponte.tieni_completato("casa", CHIUDI, t + ms(4000)), Esito::SenzaEsecutore, "garage già chiuso: nulla da chiudere");
        dai_tempo();
        assert_eq!(esiti.load(Ordering::SeqCst), 0, "né «Chiudi» né «Apri» sono partiti");
        assert!(ponte.comandi_delicati.borrow().is_empty());
    }

    /// Un cambio di un altro elemento non annulla la pressione; lo stesso elemento che cambia
    /// restando uguale (stesso verbo) nemmeno.
    #[test]
    fn un_altro_elemento_non_annulla_la_pressione() {
        let (_s, ponte, esiti, _c) = ponte_con(vec![garage(GARAGE, "open"), serratura_in("lock.porta", "locked")]);
        let t = Instant::now();
        ponte.tieni_premuto("casa", CHIUDI, t);
        ponte.ricevi(CasaEvento::Dati(Arc::new(menu(vec![], vec![vec![garage(GARAGE, "open"), serratura_in("lock.porta", "unlocked")]]))));
        assert_eq!(ponte.delicata.borrow().premuto(), Some("casa/cover.garage/chiudi"));
        assert_eq!(ponte.tieni_completato("casa", CHIUDI, t + ms(4000)), Esito::Eseguita);
        aspetta_esiti(&esiti, 1);
    }

    /// Garage sparito dal menu o non disponibile mentre lo si tiene premuto: nessuna azione.
    #[test]
    fn garage_sparito_o_non_disponibile_non_si_comanda() {
        for dopo in [vec![vec![]], vec![vec![non_disponibile(garage(GARAGE, "open"))]]] {
            let (_s, ponte, esiti, _c) = ponte_con(vec![garage(GARAGE, "open")]);
            let t = Instant::now();
            ponte.tieni_premuto("casa", CHIUDI, t);
            ponte.ricevi(CasaEvento::Dati(Arc::new(menu(vec![], dopo))));
            assert_eq!(ponte.tieni_completato("casa", CHIUDI, t + ms(4000)), Esito::Rifiutata);
            dai_tempo();
            assert_eq!(esiti.load(Ordering::SeqCst), 0);
        }
    }

    /// Senza la casa connessa nessuna azione parte, nemmeno con 4 s validi.
    #[test]
    fn senza_connessione_nessun_comando() {
        let (_s, ponte, esiti, _c) = ponte_con(vec![garage(GARAGE, "open")]);
        let t = Instant::now();
        ponte.tieni_premuto("casa", CHIUDI, t);
        ponte.ricevi(CasaEvento::Stato(StatoConnessione::Disconnesso));
        assert_eq!(ponte.delicata.borrow().premuto(), None, "la casa che cade annulla la pressione");
        assert_eq!(ponte.tieni_completato("casa", CHIUDI, t + ms(4000)), Esito::Rifiutata);
        // Anche una pressione fatta a casa scollegata non manda nulla.
        ponte.tieni_premuto("casa", CHIUDI, t);
        assert_eq!(ponte.tieni_completato("casa", CHIUDI, t + ms(4000)), Esito::SenzaEsecutore);
        dai_tempo();
        assert_eq!(esiti.load(Ordering::SeqCst), 0);
    }

    /// Un clic semplice, un tocco sulla card (anche dopo la guardia) e il tocco diretto non
    /// comandano mai una card delicata.
    #[test]
    fn un_clic_non_comanda_mai_una_card_delicata() {
        let (_s, ponte, esiti, _c) = ponte_con(vec![garage(GARAGE, "open"), serratura_in("lock.porta", "locked")]);
        let dopo = Instant::now() + ms(2000);
        for id in [GARAGE, "lock.porta"] {
            ponte.tocca(id);
            ponte.tocca_card("casa", id);
            ponte.tocca_card_alle("casa", id, dopo);
            ponte.tocca_card_alle("casa", id, dopo);
        }
        dai_tempo();
        assert_eq!(esiti.load(Ordering::SeqCst), 0, "nessun comando");
        assert!(ponte.comandi_delicati.borrow().is_empty());
        assert!(ponte.ottimismo.borrow().numero(GARAGE).is_none());
    }

    /// La guardia di 600 ms della Casa vale anche per la pressione: una card nata sotto un clic
    /// (la pagina è appena passata a «piena») non comincia una pressione.
    #[test]
    fn la_guardia_di_600_ms_vale_per_la_pressione() {
        let (_s, ponte, esiti, _c) = ponte_con(vec![garage(GARAGE, "open")]);
        let t = Instant::now();
        ponte.card_casa_dal.set(t + ms(600));
        ponte.tieni_premuto("casa", CHIUDI, t + ms(100));
        assert_eq!(ponte.delicata.borrow().premuto(), None, "nei 600 ms la pressione non comincia");
        assert_eq!(ponte.tieni_completato("casa", CHIUDI, t + ms(4200)), Esito::Rifiutata);
        dai_tempo();
        assert_eq!(esiti.load(Ordering::SeqCst), 0);
        // Passata la guardia la pressione vale.
        ponte.tieni_premuto("casa", CHIUDI, t + ms(600));
        assert_eq!(ponte.tieni_completato("casa", CHIUDI, t + ms(4600)), Esito::Eseguita);
        aspetta_esiti(&esiti, 1);
    }

    /// m2 della revisione finale di F5: la pressione scartata dalla guardia dei 600 ms è dichiarata
    /// rifiutata (l'interfaccia ferma il riempimento) e una pressione vecchia sullo stesso id non
    /// resta viva: il completato che arriva dopo non esegue.
    #[test]
    fn la_pressione_rifiutata_e_dichiarata_e_rilascia() {
        let (_s, ponte, esiti, _c) = ponte_con(vec![garage(GARAGE, "open")]);
        let t = Instant::now();
        ponte.delicata.borrow_mut().premi(&super::id_delicata("casa", CHIUDI), t);
        ponte.card_casa_dal.set(t + ms(600));
        assert!(ponte.tieni_premuto("casa", CHIUDI, t + ms(100)), "nei 600 ms la pressione è rifiutata");
        assert_eq!(ponte.delicata.borrow().premuto(), None, "e quella vecchia è rilasciata");
        assert_eq!(ponte.tieni_completato("casa", CHIUDI, t + ms(4100)), Esito::Rifiutata);
        dai_tempo();
        assert_eq!(esiti.load(Ordering::SeqCst), 0);
        assert!(!ponte.tieni_premuto("casa", CHIUDI, t + ms(700)), "passata la guardia la pressione è accettata");
    }

    /// Il comando riuscito toglie un «Non riuscito» di prima (la card riprova da capo).
    #[test]
    fn il_comando_riparte_senza_il_vecchio_errore() {
        let (_s, ponte, esiti, _c) = ponte_con(vec![garage(GARAGE, "open")]);
        ponte.errori.borrow_mut().insert(GARAGE.to_owned(), "guasto".into());
        let t = Instant::now();
        ponte.tieni_premuto("casa", CHIUDI, t);
        assert_eq!(ponte.tieni_completato("casa", CHIUDI, t + ms(4000)), Esito::Eseguita);
        assert!(ponte.errori.borrow().get(GARAGE).is_none());
        aspetta_esiti(&esiti, 1);
    }
}
