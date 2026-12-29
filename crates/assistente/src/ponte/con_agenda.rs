//! L'Agenda nel ponte (H3, Task 5; spec §4.7): il modulo con una vita sua ([`ModuloAgenda`], che
//! implementa `moduli::modulo::Modulo`), le voci «Impegno tra poco» e le azioni di carta e voci. Quando
//! e come si legge lo decide `con_google`; che cosa si mostra lo dicono le funzioni pure di
//! `moduli::agenda`.
//!
//! Gli eventi vivono solo qui, in memoria (H3-7): spento il modulo, scollegato o cambiato l'account
//! spariscono con le loro voci. Voci e carte portano solo il numero dell'impegno; al clic si ritrova
//! l'evento e se ne ricontrolla il link (D19).

use super::{aggiorna_modello, scrivi_se_cambia, Ponte};
use crate::arbitro::Attivita;
use crate::attenzione::{voce_agenda, PREFISSO_AGENDA, PULSANTE_APRI_EVENTO};
use crate::avvisi::TipoAvviso;
use crate::finestra_impostazioni::{apri_al_punto, PUNTO_GOOGLE};
use crate::moduli::agenda::{self, Avviso, Chiave, Evento, GIORNI};
use crate::moduli::modulo::{attivo, Modulo};
use crate::moduli::{pagina_agenda, Identita, Riassunto, AGENDA};
use crate::ponte::con_google::StatoGoogle;
use api_google::{CalendarioLetto, EventoLetto};
use casa_core::diagnosi::Contatore;
use chrono::{DateTime, Days, NaiveDateTime, Utc};
use slint::{Model, SharedString};
use std::any::Any;
use std::cell::RefMut;
use std::collections::HashSet;
use std::time::{Duration, Instant};

/// Perché un link non si è aperto, nella testata della pagina.
pub(super) const NON_SI_APRE: &str = "Il browser non si apre";
pub(super) const IN_PROVA: &str = "In prova non si apre";

/// L'ora e il fuso: quelli del PC in produzione, finti nei test.
pub struct Tempo {
    pub adesso: Box<dyn Fn() -> i64>,
    pub locale: Box<dyn Fn(i64) -> NaiveDateTime>,
}

pub struct ModuloAgenda {
    tempo: Tempo,
    acceso: bool,
    /// «Quando avvisarti di un impegno»: 0 = all'inizio.
    minuti: u32,
    stato: StatoGoogle,
    eventi: Vec<Evento>,
    /// Quando si sono letti.
    letti_alle: i64,
    ultimo_n: u32,
    /// Gli impegni già avvisati, finché stanno in agenda o devono ancora cominciare: una voce archiviata
    /// non torna, nemmeno se l'impegno sparisce (un calendario saltato) e ricompare.
    detti: HashSet<Chiave>,
    /// Le voci messe: numero, impegno e quando si tolgono.
    voci: Vec<(u32, Chiave, i64)>,
}

impl ModuloAgenda {
    pub fn nuovo(tempo: Tempo) -> ModuloAgenda {
        ModuloAgenda {
            tempo,
            acceso: false,
            minuti: 0,
            stato: StatoGoogle::DaCollegare,
            eventi: Vec::new(),
            letti_alle: 0,
            ultimo_n: 0,
            detti: HashSet::new(),
            voci: Vec::new(),
        }
    }

    /// Una lettura riuscita. Un impegno che c'era tiene il suo numero, uno nuovo ne prende uno mai usato:
    /// il clic su una voce vecchia non apre un altro impegno.
    fn leggi(&mut self, letti: Vec<(CalendarioLetto, Vec<EventoLetto>)>) {
        let mut nuovi = agenda::eventi_da(letti, &*self.tempo.locale);
        for e in &mut nuovi {
            e.n = match self.eventi.iter().find(|v| v.chiave == e.chiave) {
                Some(v) => v.n,
                None => {
                    self.ultimo_n += 1;
                    self.ultimo_n
                }
            };
        }
        self.eventi = nuovi;
        self.letti_alle = (self.tempo.adesso)();
        self.detti.retain(|c| c.inizio > self.letti_alle || self.eventi.iter().any(|e| e.chiave == *c));
    }

    /// Con l'accesso morto non si sa più se gli impegni ci sono ancora: valgono fino alla mezzanotte del
    /// giorno in cui si sono letti. Vero se sono scaduti, adesso o prima.
    fn scadi(&mut self) -> bool {
        let l = &*self.tempo.locale;
        let scaduti = self.stato == StatoGoogle::DaRicollegare && l((self.tempo.adesso)()).date() > l(self.letti_alle).date();
        if scaduti {
            self.eventi.clear();
        }
        scaduti
    }

    /// Via gli eventi; le loro voci le toglie il prossimo `voci_finite`.
    fn dimentica(&mut self) {
        self.eventi.clear();
        self.detti.clear();
    }

    /// Gli avvisi da mettere adesso, segnati come detti.
    fn avvisi(&mut self) -> Vec<Avviso> {
        let dovuti = agenda::avvisi_dovuti(&self.eventi, &self.detti, self.minuti, (self.tempo.adesso)(), &*self.tempo.locale);
        for a in &dovuti {
            self.detti.insert(a.chiave.clone());
            self.voci.push((a.n, a.chiave.clone(), a.fino));
        }
        dovuti
    }

    /// I numeri delle voci da togliere: impegno iniziato, spostato, cancellato o rifiutato.
    fn voci_finite(&mut self) -> Vec<u32> {
        let adesso = (self.tempo.adesso)();
        let (restano, finite) =
            self.voci.drain(..).partition(|(_, c, fino)| adesso < *fino && self.eventi.iter().any(|e| e.chiave == *c));
        self.voci = restano;
        let finite: Vec<(u32, Chiave, i64)> = finite;
        finite.into_iter().map(|(n, _, _)| n).collect()
    }

    /// Da `unix` alla fine del sesto giorno, nell'ora locale.
    fn finestra(&self, unix: i64) -> Option<(DateTime<Utc>, DateTime<Utc>)> {
        let l = &*self.tempo.locale;
        let fine = agenda::mezzanotte(l(unix).date().checked_add_days(Days::new(GIORNI))?, l);
        Some((DateTime::from_timestamp(unix, 0)?, DateTime::from_timestamp(fine, 0)?))
    }
}

impl Modulo for ModuloAgenda {
    fn identita(&self) -> &'static Identita {
        &AGENDA
    }

    fn avvia(&mut self) {
        self.acceso = true;
    }

    fn ferma(&mut self) {
        self.acceso = false;
        self.dimentica();
    }

    fn riassunto(&self, _ora: Instant) -> Riassunto {
        agenda::riassunto(&self.stato, &self.eventi, (self.tempo.adesso)(), &*self.tempo.locale)
    }

    /// Le azioni della carta le esegue il ponte (`agenda_azione`): servono browser, rete e Impostazioni.
    fn azione(&mut self, _id: &str) -> bool {
        false
    }

    fn attivita(&self, ora: Instant) -> Vec<Attivita> {
        agenda::attivita(&self.eventi, (self.tempo.adesso)(), ora, &*self.tempo.locale).into_iter().collect()
    }

    fn prossimo_cambio(&self, _ora: Instant) -> Option<Duration> {
        let adesso = (self.tempo.adesso)();
        let poi = agenda::prossimo_cambio(&self.eventi, self.minuti, adesso, &*self.tempo.locale)?;
        Some(Duration::from_secs(poi.abs_diff(adesso)))
    }
}

/// L'ora del PC. Fuori dagli anni che `chrono` sa scrivere vale l'estremo: una data assurda non deve
/// mandare in panico.
#[cfg(windows)]
fn tempo_vero() -> Tempo {
    let locale = |t: i64| {
        let t = DateTime::from_timestamp(t.clamp(0, 253_402_300_799), 0).unwrap_or_default();
        t.with_timezone(&chrono::Local).naive_local()
    };
    Tempo { adesso: Box::new(crate::orologio::adesso_unix), locale: Box::new(locale) }
}

impl Ponte {
    /// All'avvio (solo Windows, da `main`).
    #[cfg(windows)]
    pub fn avvia_agenda(&self) {
        self.installa_agenda(tempo_vero());
    }

    /// L'Agenda fra i moduli vivi, avviata se è accesa nella configurazione.
    pub(super) fn installa_agenda(&self, tempo: Tempo) {
        let mut m = ModuloAgenda::nuovo(tempo);
        if self.casa.con_config(|c| attivo(&c.moduli, AGENDA.id)) {
            m.avvia();
        }
        self.moduli_vivi.borrow_mut().push(Box::new(m));
        self.agenda_segui(Instant::now());
    }

    fn agenda(&self) -> Option<RefMut<'_, ModuloAgenda>> {
        RefMut::filter_map(self.moduli_vivi.borrow_mut(), |vivi| {
            vivi.iter_mut().find_map(|m| (m.as_mut() as &mut dyn Any).downcast_mut::<ModuloAgenda>())
        })
        .ok()
    }

    /// Che periodo leggere; `None` se il modulo non c'è o è spento.
    pub(super) fn agenda_finestra(&self, unix: i64) -> Option<(DateTime<Utc>, DateTime<Utc>)> {
        self.agenda().filter(|m| m.acceso)?.finestra(unix)
    }

    /// Una lettura riuscita di questa generazione; chi chiama poi fa `agenda_segui`.
    pub(super) fn agenda_letta(&self, letti: Vec<(CalendarioLetto, Vec<EventoLetto>)>) {
        if let Some(mut m) = self.agenda().filter(|m| m.acceso) {
            m.leggi(letti);
        }
    }

    /// L'account non è più quello: via gli eventi. Chi chiama poi fa `agenda_segui`.
    pub(super) fn agenda_dimentica(&self) {
        if let Some(mut m) = self.agenda() {
            m.dimentica();
        }
    }

    /// Gli impegni non valgono più (da ricollegare, passata la mezzanotte). Da chiedere prima di
    /// `agenda_segui`, che porta al modulo lo stato nuovo.
    pub(super) fn agenda_scaduta(&self) -> bool {
        self.agenda().is_some_and(|mut m| m.scadi())
    }

    /// Qualcosa è cambiato (lettura, account, minuti, interruttore): voci, carta, pillola e sveglia.
    pub(super) fn agenda_segui(&self, ora: Instant) {
        let stato = self.google_stato(AGENDA.id);
        let minuti = self.casa.con_config(|c| c.google.avviso_min);
        match self.agenda() {
            Some(mut m) => (m.stato, m.minuti) = (stato, minuti),
            None => return,
        }
        self.agenda_voci(ora);
        self.scrivi_pagina_agenda();
        self.ricerca_aggiorna();
        self.moduli_aggiorna(AGENDA.id);
        self.aggiorna_umore_a(ora);
        self.arma_sveglia_moduli(ora);
    }

    /// Toglie le voci finite e mette quelle dovute.
    pub(super) fn agenda_voci(&self, ora: Instant) {
        let (finite, avvisi) = match self.agenda() {
            Some(mut m) => {
                m.scadi();
                let finite = m.voci_finite();
                let avvisi = m.avvisi();
                let con_link = |n| m.eventi.iter().any(|e| e.n == n && e.link().is_some());
                (finite, avvisi.into_iter().map(|a| (con_link(a.n), a)).collect::<Vec<_>>())
            }
            None => return,
        };
        for n in finite {
            self.togli_voce(&format!("{PREFISSO_AGENDA}{n}"));
        }
        for (con_link, a) in avvisi {
            self.metti_voce_tipo_alle(voce_agenda(a.n, a.titolo, a.dettaglio, con_link, ora), Some(TipoAvviso::AgendaEvento), true, ora);
        }
    }

    /// La pagina coi dati di adesso, solo se è aperta e solo ciò che cambia. Se le righe cambiano il fuoco
    /// resta sul suo impegno; se quello è sparito va all'impegno che ne prende il posto.
    pub fn scrivi_pagina_agenda(&self) {
        if self.pagina_aperta.get() != Some(AGENDA.id) {
            return;
        }
        let (righe, mut sintesi, mut stato, nota) = {
            let Some(m) = self.agenda() else { return };
            let (adesso, l) = ((m.tempo.adesso)(), &*m.tempo.locale);
            (
                pagina_agenda::righe(&m.eventi, adesso, l),
                pagina_agenda::sintesi(&m.stato, &m.eventi, adesso, l),
                pagina_agenda::stato(&m.stato, &m.eventi, adesso, l),
                pagina_agenda::nota(&m.stato),
            )
        };
        if self.google_in_lettura() {
            pagina_agenda::provo(&mut sintesi, &mut stato);
        }
        if !self.agenda_errore.get().is_empty() {
            sintesi.sotto = format!("· {}", self.agenda_errore.get()).into();
        }
        let Some(p) = self.pannello.borrow().upgrade() else { return };
        let prima: Vec<_> = self.agenda_righe.iter().collect();
        let fuoco = usize::try_from(p.get_agenda_fuoco()).ok().and_then(|f| pagina_agenda::fuoco_dopo(&prima, f, &righe));
        let scritte = aggiorna_modello(&self.agenda_righe, righe);
        self.casa.diagnosi().conta_n(Contatore::ui_righe, scritte);
        if let Some(f) = fuoco {
            scrivi_se_cambia(p.get_agenda_fuoco(), f as i32, |v| p.set_agenda_fuoco(v));
        }
        scrivi_se_cambia(p.get_agenda_sintesi(), sintesi, |v| p.set_agenda_sintesi(v));
        scrivi_se_cambia(p.get_agenda_stato(), stato, |v| p.set_agenda_stato(v));
        scrivi_se_cambia(p.get_agenda_nota(), SharedString::from(nota), |v| p.set_agenda_nota(v));
    }

    /// Il pannello ha cambiato pagina: quella lasciata si svuota, quella aperta si scrive.
    pub(super) fn agenda_pagina_da_capo(&self) {
        self.agenda_errore.set("");
        if self.agenda_righe.row_count() > 0 {
            self.agenda_righe.set_vec(Vec::new());
        }
        if let Some(p) = self.pannello.borrow().upgrade().filter(|p| !p.get_agenda_sintesi().titolo.is_empty()) {
            p.set_agenda_sintesi(Default::default());
            p.set_agenda_stato(Default::default());
            p.set_agenda_nota(Default::default());
        }
        self.scrivi_pagina_agenda();
    }

    pub(super) fn risposte_agenda(&self) -> Vec<crate::ricerca::Risposta> {
        let m = self.agenda().filter(|m| m.acceso);
        m.map_or_else(Vec::new, |m| pagina_agenda::risposte(&m.stato, &m.eventi, (m.tempo.adesso)(), &*m.tempo.locale))
    }

    /// Un gesto nella pagina: la testata, lo stato o una riga (`riga`: il numero dell'impegno).
    pub(super) fn agenda_azione_pagina(&self, azione: &str, riga: &str) {
        match azione {
            pagina_agenda::IMPEGNO => {
                if let Ok(n) = riga.parse() {
                    self.agenda_e_chiudi(|| self.agenda_apri(n));
                }
            }
            pagina_agenda::CALENDARIO => {
                let email = self.casa.con_config(|c| c.google.email.clone());
                self.agenda_e_chiudi(|| pagina_agenda::indirizzo_calendario(&email).is_some_and(|u| self.agenda_link(&u)));
            }
            _ => self.agenda_azione(azione),
        }
    }

    /// Come un collegamento: se il browser parte il pannello si chiude, e un secondo clic intanto non apre
    /// di nuovo; se non parte la pagina dice perché.
    fn agenda_e_chiudi(&self, apri: impl FnOnce() -> bool) {
        if self.collegamento_aperto.get() {
            return;
        }
        self.agenda_errore.set("");
        let aperto = apri();
        self.scrivi_pagina_agenda();
        if aperto {
            self.collegamento_aperto.set(true);
            if let Some(chiudi) = self.chiudi_pannello.borrow().as_ref() {
                chiudi();
            }
        }
    }

    #[cfg(test)]
    pub(super) fn agenda_vuota(&self) -> bool {
        self.agenda().is_none_or(|m| m.eventi.is_empty())
    }

    /// Un'azione della carta.
    pub(super) fn agenda_azione(&self, azione: &str) {
        match azione {
            agenda::COLLEGA => apri_al_punto(PUNTO_GOOGLE, || self.chiedi_impostazioni()),
            agenda::RIPROVA => self.google_leggi_adesso(AGENDA.id),
            agenda::APRI => {
                let n = self.agenda().and_then(|m| agenda::della_carta(&m.eventi, (m.tempo.adesso)(), &*m.tempo.locale).map(|e| e.n));
                self.agenda_e_chiudi(|| n.is_some_and(|n| self.agenda_apri(n)));
            }
            _ => eprintln!("azione dell'Agenda sconosciuta"),
        }
    }

    /// Un pulsante di una voce: aperta o archiviata, se ne va. Se il browser non parte resta.
    pub(super) fn agenda_azione_voce(&self, voce: &str, n: &str, pulsante: &str) {
        let aperto = || n.parse().is_ok_and(|n| self.agenda_apri(n));
        if pulsante != PULSANTE_APRI_EVENTO || aperto() {
            self.togli_voce(voce);
        }
    }

    /// Apre l'impegno `n` nel browser; falso se non c'è più, non ha un link ammesso o il browser non
    /// parte. L'errore non si ripete: può nominare l'indirizzo.
    fn agenda_apri(&self, n: u32) -> bool {
        let link = self.agenda().and_then(|m| m.eventi.iter().find(|e| e.n == n).and_then(Evento::link));
        link.is_some_and(|l| self.agenda_link(&l))
    }

    /// Il solo punto dell'Agenda che apre il browser; riceve solo link già passati da `link_ammesso`.
    fn agenda_link(&self, link: &url::Url) -> bool {
        if self.google_in_prova() {
            self.agenda_errore.set(IN_PROVA);
            return false;
        }
        let apri = self.apri_url.borrow().clone();
        let aperto = apri(link.as_str()).is_ok();
        if !aperto {
            self.agenda_errore.set(NON_SI_APRE);
            eprintln!("agenda: il browser non parte");
        }
        aperto
    }
}

#[cfg(test)]
pub(crate) mod test {
    use super::*;
    use crate::arbitro::Mostra;
    use crate::attenzione::{Livello, PULSANTE_HO_CAPITO};
    use crate::finestra_impostazioni::punto_in_attesa;
    use crate::moduli::agenda::test::{giorni, letti, ore, roma, utc};
    use crate::moduli::registro::Registro;
    use crate::moduli::{AGENTI, CASA, COLLEGAMENTI, FOCUS, PC};
    use crate::ponte::con_google::{EsitoGoogle, EsitoLettura, Impegni, LavoroGoogle};
    use crate::ponte::test::{ponte_di_prova_con, Spegni};
    use crate::sistema::cassaforte::{Cassaforte, CassaforteMemoria, NomeSegreto};
    use api_google::{ErroreGoogle, Segreto};
    use slint::Model;
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;
    use std::sync::Arc;

    pub(crate) const COLLEGATO: &str = r#"{"google":{"clientId":"123-finto.apps.googleusercontent.com","collegato":true,
        "email":"paolo@example.com","sub":"1001","agenda":true,"mail":true}}"#;
    /// Lunedì 13/01/2020, ore 14:00 a Roma: nel passato, così l'ora vera del PC viene sempre dopo.
    pub(crate) const INIZIO: (i32, u32, u32, u32, u32) = (2020, 1, 13, 13, 0);

    /// Un ponte con l'Agenda accesa, un account collegato, l'ora finta e i lavori solo raccolti.
    pub(crate) struct Prova {
        pub p: Rc<Ponte>,
        pub adesso: Rc<Cell<i64>>,
        pub lavori: Rc<RefCell<Vec<(u64, LavoroGoogle)>>>,
        pub cassaforte: Arc<CassaforteMemoria>,
        pub aperti: Rc<RefCell<Vec<String>>>,
        pub cartella: tempfile::TempDir,
        ora: Instant,
        _pillola: crate::Pillola,
        _spegni: Spegni,
    }

    pub(crate) fn prova(config: &str) -> Prova {
        let (spegni, p, pillola, cartella) = ponte_di_prova_con(Some(config));
        // Gli stessi moduli su ogni sistema.
        p.usa_registro(Registro::con_moduli(&[], &[&AGENTI, &FOCUS, &CASA, &PC, &COLLEGAMENTI, &AGENDA]));
        let cassaforte = Arc::new(CassaforteMemoria::nuova());
        cassaforte.salva(NomeSegreto::GoogleRefresh, &Segreto::nuovo(b"1//finto".to_vec())).unwrap();
        let lavori = Rc::new(RefCell::new(Vec::new()));
        let l = lavori.clone();
        p.google_usa(
            cassaforte.clone(),
            Box::new(|_| panic!("nessuna finestra di scelta nei test")),
            Box::new(move |generazione, lavoro| l.borrow_mut().push((generazione, lavoro))),
        );
        let aperti = Rc::new(RefCell::new(Vec::new()));
        let a = aperti.clone();
        p.su_apri_url(move |url| {
            a.borrow_mut().push(url.to_owned());
            Ok(())
        });
        let (a, m, g, h, min) = INIZIO;
        let adesso = Rc::new(Cell::new(utc(a, m, g, h, min)));
        let orologio = adesso.clone();
        p.installa_agenda(Tempo { adesso: Box::new(move || orologio.get()), locale: Box::new(roma) });
        Prova { p, adesso, lavori, cassaforte, aperti, cartella, ora: Instant::now(), _pillola: pillola, _spegni: spegni }
    }

    impl Prova {
        /// Un giro dei servizi all'ora `unix`, col PC in uso.
        pub fn giro(&self, unix: i64) {
            self.adesso.set(unix);
            self.p.google_controlla_alle(unix, self.ora, Some(Duration::ZERO));
        }

        /// La generazione della sola lettura partita dall'ultima volta; `None` se non ne è partita.
        pub fn partita(&self) -> Option<u64> {
            let lavori = self.lavori.borrow_mut().drain(..).collect::<Vec<_>>();
            assert!(lavori.len() <= 1, "una alla volta");
            lavori.into_iter().next().map(|(g, l)| match l {
                LavoroGoogle::Leggi { .. } => g,
                _ => panic!("non è una lettura"),
            })
        }

        pub fn arriva(&self, generazione: u64, agenda: Result<Vec<EventoLetto>, ErroreGoogle>) {
            self.esito(generazione, agenda.map(|e| Impegni { letti: letti("Calendario segreto", e), saltati: 0 }), false);
        }

        pub fn esito(&self, generazione: u64, agenda: Result<Impegni, ErroreGoogle>, rotta: bool) {
            self.p.google_arrivato(generazione, EsitoGoogle::Letto(EsitoLettura { agenda: Some(agenda), rotta, mail: None }), self.ora);
        }

        /// La sveglia dei moduli scatta all'ora `unix`.
        pub fn sveglia(&self, unix: i64) {
            self.adesso.set(unix);
            self.p.sveglia_moduli_scattata_alle(self.ora);
        }

        /// Fra quanto scatta la sveglia dei moduli, senza il margine; `None` se è ferma.
        fn sveglia_fra(&self) -> Option<Duration> {
            let s = &self.p.sveglia_moduli;
            s.running().then(|| s.interval() - super::super::MARGINE_SVEGLIA)
        }

        /// L'attività data all'arbitro: la pillola può mostrare altro (la voce «Ricollega Google»).
        pub fn in_pillola(&self) -> bool {
            !self.p.agenda().expect("il modulo").attivita(self.ora).is_empty()
        }

        /// Un giro che legge questi eventi.
        pub fn legge(&self, unix: i64, eventi: Vec<EventoLetto>) {
            self.giro(unix);
            let g = self.partita().expect("una lettura");
            self.arriva(g, Ok(eventi));
        }

        /// (titolo, riga, azione) della carta.
        pub fn carta(&self) -> (String, String, Option<&'static str>) {
            let r = self.p.agenda().expect("il modulo").riassunto(self.ora);
            (r.titolo, r.sec, r.azione.map(|a| a.id))
        }

        /// Titolo di ogni voce dell'Agenda.
        pub fn voci(&self) -> Vec<(String, String)> {
            let attese = self.p.attese.borrow();
            attese.ordinate().iter().filter(|v| v.id.starts_with(PREFISSO_AGENDA)).map(|v| (v.id.clone(), v.titolo.clone())).collect()
        }

        pub fn voci_ricollega(&self) -> usize {
            usize::from(self.p.attese.borrow().contiene(crate::attenzione::ID_GOOGLE_RICOLLEGA))
        }

        fn mostra(&self) -> Mostra {
            self.p.mostrato.borrow().as_ref().map(|v| v.mostra.clone()).expect("la pillola ha una scelta")
        }
    }

    fn toast() -> usize {
        crate::sistema::notifiche::CHIAMATE_PROVA.with(Cell::get)
    }

    /// F6: a pannello chiuso l'avviso guardato finisce col solo passare del tempo (la sveglia dei moduli), e
    /// quello dell'impegno dopo riporta l'Agenda nella quarta tessera.
    #[test]
    fn prestito_visto_e_sceso_col_tempo() {
        let s = prova(COLLEGATO);
        s.p.casa().aggiorna_config(|c| c.panoramica = "orologio".into());
        s.p.pannello_chiuso();
        let t = s.adesso.get();
        s.legge(t, vec![ore("uno", "Riunione SAL", t + 3600, 30), ore("due", "Consegna", t + 3 * 3600, 30)]);
        let apri = || {
            let p = crate::Pannello::new().unwrap();
            s.p.riempi(&p);
            s.p.pannello_aperto(&p);
            p
        };
        let ospite = |p: &crate::Pannello| p.get_tessere().row_data(3) == Some(5);
        s.sveglia(t + 50 * 60);
        assert_eq!(s.voci().len(), 1);
        let p = apri();
        assert!(ospite(&p));
        p.set_vista("agenda".into());
        s.p.vista_cambiata(&p);
        s.p.pannello_chiuso();
        let p = apri();
        assert!(!ospite(&p), "già guardata");
        s.p.pannello_chiuso();
        assert!(s.sveglia_fra().is_some(), "armata anche da chiuso");
        s.sveglia(t + 3600);
        assert!(s.voci().is_empty());
        s.sveglia(t + 3 * 3600 - 10 * 60);
        assert_eq!(s.voci().len(), 1);
        assert!(ospite(&apri()));
    }

    /// F6: a pannello chiuso, «Archivia» e «Apri» dalla pillola tolgono l'ultima voce di un'Agenda già guardata.
    /// Il suo riassunto si calcola lì dentro, mentre la voce se ne va.
    #[test]
    fn prestito_visto_e_voce_tolta_dalla_pillola() {
        for (pulsante, aperti) in [(PULSANTE_HO_CAPITO, 0), (PULSANTE_APRI_EVENTO, 1)] {
            let s = prova(COLLEGATO);
            s.p.casa().aggiorna_config(|c| c.panoramica = "orologio".into());
            s.p.pannello_chiuso();
            let t = s.adesso.get();
            s.legge(t, vec![ore("uno", "Riunione SAL", t + 3600, 30), ore("due", "Consegna", t + 3900, 30)]);
            s.sveglia(t + 50 * 60);
            let p = crate::Pannello::new().unwrap();
            s.p.riempi(&p);
            s.p.pannello_aperto(&p);
            p.set_vista("agenda".into());
            s.p.vista_cambiata(&p);
            s.p.pannello_chiuso();
            // La seconda voce arriva da chiuso, prima che la prima finisca: l'Agenda resta guardata, e in pillola
            // c'è lei (la prima, vista nel pannello, non la allarga più).
            s.sveglia(t + 56 * 60);
            s.sveglia(t + 3600);
            let voci = s.voci();
            assert_eq!((voci.len(), s.p.registro().visti()), (1, vec!["agenda"]));
            assert_eq!(s.p.mostrato.borrow().as_ref().and_then(|v| v.voce_allargata().map(str::to_owned)).as_ref(), Some(&voci[0].0));
            crate::ponte::con_claude::test::armato(&s.p);
            s.p.azione_pillola(&voci[0].0, pulsante);
            assert!(s.voci().is_empty(), "{pulsante}");
            assert!(s.p.registro().visti().is_empty(), "{pulsante}");
            assert_eq!(s.aperti.borrow().len(), aperti, "{pulsante}: il browser finto");
        }
    }

    /// Dalla lettura alla carta, alla pillola e alla voce; la sveglia dei moduli fa il resto.
    #[test]
    fn dalla_lettura_alla_voce() {
        let s = prova(COLLEGATO);
        let t = s.adesso.get();
        assert_eq!(s.carta(), ("—".into(), crate::moduli::registro::MOTIVO_AVVIO.into(), None));
        s.legge(t, vec![ore("sal", "Riunione SAL", t + 3600, 60), giorni("v", "Compleanno", (2020, 1, 13), 1)]);
        assert_eq!(s.carta(), ("15:00".into(), "Riunione SAL".into(), Some(agenda::APRI)));
        assert!(s.voci().is_empty() && !matches!(s.mostra(), Mostra::Attivita { .. }));

        let prima = toast();
        s.adesso.set(t + 50 * 60);
        s.p.sveglia_moduli_scattata_alle(s.ora);
        let voci = s.voci();
        assert_eq!((voci.len(), voci[0].1.as_str(), toast() - prima), (1, "Tra 10 min · Riunione SAL", 1));
        {
            let attese = s.p.attese.borrow();
            let v = attese.voce(&voci[0].0).unwrap();
            assert_eq!((v.livello, v.dettaglio.as_str(), v.destinazione), (Livello::Attenzione, "Alle 15:00 · Calendario segreto", "agenda"));
            let pulsanti: Vec<(&str, &str)> = v.pulsanti.iter().map(|b| (b.id.as_str(), b.testo.as_str())).collect();
            assert_eq!(pulsanti, [(PULSANTE_APRI_EVENTO, "Apri"), (PULSANTE_HO_CAPITO, "Archivia")]);
            assert_eq!(attese.tipo(&voci[0].0), Some(TipoAvviso::AgendaEvento));
        }
        // All'inizio la voce se ne va; la pillola resta fino alla fine.
        s.adesso.set(t + 3600);
        s.p.sveglia_moduli_scattata_alle(s.ora);
        assert!(s.voci().is_empty());
        assert!(matches!(s.mostra(), Mostra::Attivita { id, .. } if id == "agenda.2"), "{:?}", s.mostra());
        s.adesso.set(t + 7200);
        s.p.sveglia_moduli_scattata_alle(s.ora);
        assert!(!matches!(s.mostra(), Mostra::Attivita { .. }), "finito");
    }

    /// I2: senza la sveglia l'avviso partirebbe solo alla lettura seguente, o mai.
    #[test]
    fn la_sveglia_si_arma() {
        const MIN: fn(u64) -> Option<Duration> = |m| Some(Duration::from_secs(m * 60));
        let s = prova(COLLEGATO);
        let t = s.adesso.get();
        assert_eq!(s.sveglia_fra(), None, "nessun impegno");
        s.legge(t, vec![ore("sal", "SAL", t + 3600, 60)]);
        assert_eq!(s.sveglia_fra(), MIN(50), "10 minuti prima");
        // «Avvisami prima»: 15 minuti, dalle Impostazioni.
        let f = crate::FinestraImpostazioni::new().unwrap();
        s.p.collega_google(&f);
        f.invoke_google_cambia_avviso(3);
        assert_eq!(s.sveglia_fra(), MIN(45));
        f.invoke_google_cambia_avviso(0);
        assert_eq!(s.sveglia_fra(), MIN(50), "all'inizio: prima entra in pillola");
        // Scattata si riarma da sé, al cambio dopo.
        s.sveglia(t + 50 * 60);
        assert_eq!(s.sveglia_fra(), MIN(10));
        s.p.cambia_modulo_attivo("agenda", false);
        assert_eq!(s.sveglia_fra(), None, "spenta");
        s.p.cambia_modulo_attivo("agenda", true);
        s.legge(t + 51 * 60, vec![ore("sal", "SAL", t + 3600, 60)]);
        assert_eq!(s.sveglia_fra(), MIN(9));
        s.p.google_scollega();
        assert_eq!(s.sveglia_fra(), None, "scollegato");
    }

    /// M2: un impegno già avvisato che sparisce e torna (un calendario saltato) non riavvisa.
    #[test]
    fn sparito_e_tornato_non_riavvisa() {
        let s = prova(COLLEGATO);
        let t = s.adesso.get();
        let sal = |inizio| vec![ore("sal", "SAL", inizio, 60)];
        let rilegge = |unix, eventi| {
            s.p.google_ricomincia();
            s.legge(unix, eventi);
        };
        let prima = toast();
        s.legge(t, sal(t + 600));
        assert_eq!((s.voci().len(), toast() - prima), (1, 1));
        rilegge(t + 60, vec![]);
        assert!(s.voci().is_empty());
        rilegge(t + 120, sal(t + 600));
        assert_eq!((s.voci().len(), toast() - prima), (0, 1), "già detto");
        // Spostato è un altro impegno, e avvisa.
        rilegge(t + 180, sal(t + 660));
        assert_eq!(toast() - prima, 2);
        // Passato l'inizio le chiavi si dimenticano.
        rilegge(t + 5000, vec![]);
        assert!(s.p.agenda().unwrap().detti.is_empty());
    }

    /// Archiviata non torna; spostato, cancellato o spento il modulo, la voce se ne va. Il numero segue
    /// l'impegno, non il posto.
    #[test]
    fn la_voce_segue_l_impegno() {
        let s = prova(COLLEGATO);
        let t = s.adesso.get();
        let sal = |inizio| ore("sal", "SAL", inizio, 60);
        s.legge(t, vec![sal(t + 1200)]);
        assert!(s.voci().is_empty());
        // Riletto con un impegno nuovo davanti: il numero resta il suo.
        s.legge(t + 900, vec![ore("altro", "Altro", t + 1100, 30), sal(t + 1200)]);
        let titoli = [("agenda.evento.1", "Tra 5 min · SAL"), ("agenda.evento.2", "Tra 4 min · Altro")];
        let voci = |s: &Prova| {
            let mut v = s.voci();
            v.sort();
            v
        };
        assert_eq!(voci(&s), titoli.map(|(a, b)| (a.to_owned(), b.to_owned())));
        s.p.azione("agenda.evento.2", PULSANTE_HO_CAPITO);
        s.p.agenda_segui(s.ora);
        assert_eq!(voci(&s).len(), 1, "archiviata non torna");
        // Spostato fuori dalla finestra: la voce di prima se ne va.
        s.p.google_ricomincia();
        s.legge(t + 905, vec![sal(t + 9000)]);
        assert!(s.voci().is_empty());
        // Avvisato di nuovo, poi cancellato o rifiutato.
        s.p.google_ricomincia();
        s.legge(t + 8500, vec![sal(t + 9000)]);
        assert_eq!(s.voci().len(), 1, "spostato è un altro impegno");
        s.p.google_ricomincia();
        s.legge(t + 8505, vec![]);
        assert!(s.voci().is_empty(), "cancellato");
        // Spento il modulo: via voci, eventi e attività, e un esito tardivo non li rimette.
        s.p.google_ricomincia();
        s.legge(t + 8510, vec![sal(t + 9060)]);
        assert_eq!(s.voci().len(), 1);
        s.p.google_ricomincia();
        s.giro(t + 8515);
        let g = s.partita().unwrap();
        s.p.cambia_modulo_attivo("agenda", false);
        assert!(s.voci().is_empty() && !matches!(s.mostra(), Mostra::Attivita { .. }));
        s.arriva(g, Ok(vec![sal(t + 9060)]));
        assert!(s.voci().is_empty() && s.p.agenda().unwrap().eventi.is_empty());
        s.p.cambia_modulo_attivo("agenda", true);
        s.giro(t + 8520);
        let g = s.partita().expect("riacceso si rilegge subito");
        // Spento e riacceso mentre legge: lo stesso account, l'esito vale.
        s.p.cambia_modulo_attivo("agenda", false);
        s.p.cambia_modulo_attivo("agenda", true);
        s.arriva(g, Ok(vec![]));
        assert_eq!(s.carta().0, "Niente in agenda");
    }

    /// H3-9: solo Google Calendar, e solo l'impegno della voce.
    #[test]
    fn link_estraneo_non_si_apre() {
        for link in [
            "http://www.google.com/x", "https://evil.it", "https://www.google.com.evil.it", "https://www.google.com@evil.it",
            "https://www.google.com:8443", "javascript:alert(1)",
        ] {
            let s = prova(COLLEGATO);
            let t = s.adesso.get();
            s.legge(t, vec![EventoLetto { link: Some(link.into()), ..ore("x", "SAL", t + 300, 60) }]);
            assert_eq!(s.carta().2, None, "{link}: niente «Apri»");
            let id = s.voci()[0].0.clone();
            let pulsanti = s.p.attese.borrow().voce(&id).unwrap().pulsanti.len();
            assert_eq!(pulsanti, 1, "{link}: solo «Archivia»");
            s.p.azione(&id, PULSANTE_APRI_EVENTO);
            s.p.azione_modulo("agenda", agenda::APRI);
            assert!(s.aperti.borrow().is_empty(), "{link}");
        }
        let s = prova(COLLEGATO);
        let t = s.adesso.get();
        s.legge(t, vec![ore("x", "SAL", t + 300, 60)]);
        let id = s.voci()[0].0.clone();
        s.p.azione("agenda.evento.99", PULSANTE_APRI_EVENTO);
        s.p.azione("agenda.evento.x", PULSANTE_APRI_EVENTO);
        assert!(s.aperti.borrow().is_empty(), "un numero che non c'è");
        s.p.azione(&id, PULSANTE_APRI_EVENTO);
        assert_eq!(*s.aperti.borrow(), ["https://www.google.com/calendar/event?eid=x"]);
        assert!(s.voci().is_empty(), "aperto: la voce se ne va");
        s.p.azione_modulo("agenda", agenda::APRI);
        assert_eq!(s.aperti.borrow().len(), 2, "dalla carta");
    }

    /// H3-7: titoli, calendari e link non arrivano mai su disco.
    #[test]
    fn nessun_file_con_titoli() {
        let s = prova(COLLEGATO);
        let t = s.adesso.get();
        s.legge(t, vec![ore("id-segreto", "Titolo segreto", t + 300, 60)]);
        assert_eq!(s.voci().len(), 1);
        assert!(!format!("{:?}", s.p.casa.config()).contains("segreto"));
        s.p.casa.aggiorna_config(|c| c.google.avviso_min = 15);
        s.p.azione(&s.voci()[0].0, PULSANTE_HO_CAPITO);
        s.p.cambia_modulo_attivo("agenda", false);
        crate::ponte::spegni();
        // Il file lo scrive il thread della casa: si aspetta il valore nuovo.
        let file = s.cartella.path().join("assistente.json");
        let scritto = (0..250).any(|_| {
            std::thread::sleep(Duration::from_millis(20));
            std::fs::read_to_string(&file).is_ok_and(|t| t.contains("\"avvisoMin\": 15") || t.contains("\"avvisoMin\":15"))
        });
        assert!(scritto);
        let mut cartelle = vec![s.cartella.path().to_owned()];
        let mut visti = 0;
        while let Some(c) = cartelle.pop() {
            for f in std::fs::read_dir(&c).unwrap().map(|f| f.unwrap().path()) {
                if f.is_dir() {
                    cartelle.push(f);
                    continue;
                }
                let byte = match std::fs::read(&f) {
                    // Il provvisorio di un salvataggio in corso ha appena preso il nome vero: da capo.
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                        cartelle.push(c.clone());
                        break;
                    }
                    byte => byte.unwrap(),
                };
                let testo = String::from_utf8_lossy(&byte).into_owned();
                visti += 1;
                for vietato in ["Titolo segreto", "Calendario segreto", "id-segreto", "lavoro@example.com"] {
                    assert!(!testo.contains(vietato), "{vietato} in {f:?}");
                }
            }
        }
        assert!(visti > 0);
    }

    /// Review 1, §1.6: un permesso passa davanti a impegno in corso e avviso.
    #[test]
    fn permesso_passa_con_agenda() {
        let s = prova(COLLEGATO);
        let t = s.adesso.get();
        s.legge(t, vec![ore("sal", "SAL", t + 300, 60)]);
        let id = s.voci()[0].0.clone();
        assert_eq!(s.mostra(), Mostra::Attenzione { voce_id: id.clone() }, "l'avviso allarga la pillola");
        let prima = toast();
        let _decisione = s.p.permesso_di_prova(1, "s1", 1);
        let permesso = s.p.attese.borrow().ids_con_prefisso(crate::claude::PREFISSO_PERMESSO).remove(0);
        assert_eq!(s.mostra(), Mostra::Bloccante { voce_id: permesso.clone(), altri: 0 });
        assert_eq!(toast() - prima, 1, "il toast del permesso");
        let pulsanti: Vec<String> = s.p.attese.borrow().voce(&permesso).unwrap().pulsanti.iter().map(|b| b.id.clone()).collect();
        assert!(pulsanti.iter().any(|b| b == "nega") && !pulsanti.iter().any(|b| b == PULSANTE_APRI_EVENTO), "{pulsanti:?}");
        // Una lettura che arriva adesso non lo sposta.
        s.p.agenda_segui(Instant::now());
        assert!(matches!(s.mostra(), Mostra::Bloccante { .. }));
        s.p.permesso_finito_di_prova(1);
        s.p.azione(&id, PULSANTE_HO_CAPITO);
        s.p.aggiorna_umore_a(Instant::now() + Duration::from_secs(60));
        assert!(matches!(s.mostra(), Mostra::Attivita { id, .. } if id == "agenda.1"), "torna l'evento");
    }

    /// Le azioni della carta senza un impegno, e il clic sulla pillola.
    #[test]
    fn azioni_della_carta_e_pillola() {
        let s = prova(r#"{"google":{"clientId":"123-finto.apps.googleusercontent.com"}}"#);
        assert_eq!(s.carta(), ("—".into(), "Collega Google ›".into(), Some(agenda::COLLEGA)));
        let chieste = Rc::new(Cell::new(0));
        let c = chieste.clone();
        s.p.su_apri_impostazioni(move || c.set(c.get() + 1));
        s.p.azione_modulo("agenda", agenda::COLLEGA);
        assert_eq!((chieste.get(), punto_in_attesa()), (1, Some(PUNTO_GOOGLE)));
        s.p.azione_modulo("agenda", agenda::RIPROVA);
        assert_eq!(s.partita(), None, "scollegato non legge");

        let s = prova(COLLEGATO);
        let t = s.adesso.get();
        s.giro(t);
        let g = s.partita().unwrap();
        s.arriva(g, Err(ErroreGoogle::Rete));
        assert_eq!(s.carta(), ("Non raggiungibile".into(), "Non raggiungo Google".into(), Some(agenda::RIPROVA)));
        s.p.azione_modulo("agenda", agenda::RIPROVA);
        let g = s.partita().expect("subito");
        s.p.azione_modulo("agenda", agenda::RIPROVA);
        assert_eq!(s.partita(), None, "ce n'è già una");
        s.arriva(g, Ok(vec![ore("sal", "SAL", t - 1200, 60)]));
        assert!(matches!(s.mostra(), Mostra::Attivita { .. }));
        assert_eq!(s.p.apertura_dalla_pillola(true), super::super::DallaPillola::Vista("agenda"));
        let pannello = crate::Pannello::new().unwrap();
        s.p.riempi(&pannello);
        assert!(pannello.get_moduli().iter().any(|m| m.id == "agenda"));
    }

    // ─── La pagina (H3, Task 6) ───

    /// Il pannello sulla pagina Agenda, che segue il ponte come quello vero.
    pub fn sulla_pagina(s: &Prova) -> crate::Pannello {
        use slint::ComponentHandle;
        crate::test_ui::piattaforma_di_prova();
        let p = crate::Pannello::new().unwrap();
        crate::pannello::collega_fuoco(&p);
        p.set_aperto(true);
        p.show().unwrap();
        p.window().dispatch_event(slint::platform::WindowEvent::WindowActiveChanged(true));
        p.global::<crate::Fuochi>().set_pronti(true);
        s.p.riempi(&p);
        s.p.pannello_aperto(&p);
        let (ponte, debole) = (s.p.clone(), p.as_weak());
        p.on_vista_cambiata(move || ponte.vista_cambiata(&debole.upgrade().unwrap()));
        p.set_vista("agenda".into());
        slint::platform::update_timers_and_animations();
        // Aperto, il pannello fa rileggere: qui le letture le decidono i test.
        s.p.google_fine_lettura_di_prova();
        s.lavori.borrow_mut().clear();
        p
    }

    pub fn titoli(p: &crate::Pannello) -> Vec<String> {
        p.get_agenda_righe().iter().map(|r| r.titolo.to_string()).collect()
    }

    pub fn testata(p: &crate::Pannello) -> String {
        let s = p.get_agenda_sintesi();
        format!("{} {} [{}]", s.titolo, s.sotto, s.azione_testo)
    }

    /// Dalla lettura alla pagina, e la pagina segue l'ora, gli errori e i calendari saltati.
    #[test]
    fn la_pagina_segue_le_letture() {
        let s = prova(COLLEGATO);
        let t = s.adesso.get();
        let p = sulla_pagina(&s);
        s.giro(t);
        let g = s.partita().unwrap();
        s.esito(g, Ok(Impegni { letti: letti("Lavoro", vec![ore("a", "SAL", t + 3600, 60), ore("b", "Poi", t + 9000, 60)]), saltati: 2 }), false);
        assert_eq!(titoli(&p), ["OGGI", "SAL", "Poi"]);
        assert_eq!(testata(&p), "2 impegni oggi · prossimo alle 15:00 [Apri Google Calendar]");
        assert_eq!(p.get_agenda_nota(), "2 calendari non si leggono");
        // In corso, poi finito: basta la sveglia dei moduli.
        s.sveglia(t + 3600);
        assert_eq!(p.get_agenda_righe().row_data(1).map(|r| r.in_corso), Some(true));
        s.sveglia(t + 7200);
        assert_eq!(titoli(&p), ["OGGI", "Poi"]);
        // Google non risponde: le righe restano, la nota no; l'età segue i minuti.
        s.giro(t + 7200);
        let g = s.partita().unwrap();
        s.arriva(g, Err(ErroreGoogle::Rete));
        assert_eq!((titoli(&p).len(), testata(&p).as_str()), (2, "Non raggiungo Google · 2 h fa [Riprova]"));
        assert_eq!(p.get_agenda_nota(), "");
        s.adesso.set(t + 7200 + 60);
        crate::pannello::aggiorna_ora(&s.p, &p);
        assert_eq!(testata(&p), "Non raggiungo Google · 2 h 1 min fa [Riprova]");
        // «Riprova» dice che sta provando.
        s.p.azione_pagina("agenda", agenda::RIPROVA, "");
        assert_eq!(testata(&p), "Non raggiungo Google · 2 h 1 min fa [Provo…]");
        let g = s.partita().unwrap();
        s.arriva(g, Err(ErroreGoogle::ConcessioneScaduta));
        assert_eq!((titoli(&p).len(), testata(&p).as_str()), (2, "Google da ricollegare  [Ricollega]"));
        // Passata la mezzanotte non si sa più: via le righe.
        s.sveglia(t + 10 * 3600);
        assert_eq!((titoli(&p).len(), p.get_agenda_stato().azione_testo.as_str()), (0, "Ricollega"));
        // Spento il modulo la pagina non resta.
        s.p.cambia_modulo_attivo("agenda", false);
        assert_eq!(p.get_vista(), "panoramica");
    }

    /// Spento e riacceso, il modulo non ricorda di aver letto: la pagina non dice «Nessun impegno» finché
    /// non lo sa, e senza rete dice che non raggiunge Google.
    #[test]
    fn riacceso_non_dice_nessun_impegno_senza_saperlo() {
        use crate::TipoStatoPaginaUi::{FuoriServizio, PrimoAvvio, Vuoto};
        let s = prova(COLLEGATO);
        let t = s.adesso.get();
        s.legge(t, vec![ore("sal", "SAL", t + 3600, 60)]);
        s.p.cambia_modulo_attivo("agenda", false);
        s.p.cambia_modulo_attivo("agenda", true);
        assert_eq!(s.p.google_stato("agenda"), StatoGoogle::PrimaLettura);
        let p = sulla_pagina(&s);
        let vista = |p: &crate::Pannello| (p.get_agenda_stato().tipo, p.get_agenda_stato().frase.to_string(), titoli(p).len());
        assert_eq!(vista(&p), (PrimoAvvio, "Leggo gli impegni".into(), 0));
        s.giro(t + 5);
        let g = s.partita().expect("riacceso si rilegge al primo giro");
        s.arriva(g, Err(ErroreGoogle::Rete));
        assert_eq!(vista(&p), (FuoriServizio, "Non raggiungo Google".into(), 0));
        s.giro(t + 65);
        let g = s.partita().expect("il conto degli errori è ripartito");
        s.arriva(g, Ok(vec![]));
        assert_eq!(vista(&p), (Vuoto, "Nessun impegno nei prossimi giorni".into(), 0));
    }

    /// Un ponte con due impegni letti e la pagina aperta.
    fn pagina_con(eventi: Vec<EventoLetto>) -> (Prova, crate::Pannello) {
        let s = prova(COLLEGATO);
        s.legge(s.adesso.get(), eventi);
        let p = sulla_pagina(&s);
        (s, p)
    }

    /// D19, H3-9: la riga porta solo un numero; il link si ritrova e si ricontrolla al clic.
    #[test]
    fn la_pagina_apre_solo_i_link_ammessi() {
        let t = utc(2020, 1, 13, 13, 0);
        let senza = |id: &str, link: Option<&str>| EventoLetto { link: link.map(Into::into), ..ore(id, id, t + 7200, 60) };
        let (s, p) = pagina_con(vec![ore("sal", "SAL", t + 3600, 60), senza("x-estraneo", Some("https://evil.it/x")), senza("y-senza", None)]);
        let chiusure = Rc::new(Cell::new(0));
        let c = chiusure.clone();
        s.p.su_chiudi_pannello(move || c.set(c.get() + 1));
        let righe: Vec<_> = p.get_agenda_righe().iter().filter(|r| r.genere == 1).collect();
        assert_eq!(righe.iter().map(|r| r.apribile).collect::<Vec<_>>(), [true, false, false]);
        assert!(p.get_agenda_righe().iter().all(|r| !format!("{r:?}").contains("http")), "nessun link nelle righe");
        for id in [righe[1].id.as_str(), righe[2].id.as_str(), "99", "x", "", "https://evil.it"] {
            s.p.azione_pagina("agenda", crate::moduli::pagina_agenda::IMPEGNO, id);
        }
        assert!(s.aperti.borrow().is_empty() && chiusure.get() == 0);
        // Il browser non parte: il pannello resta e lo dice, finché non si apre o si cambia pagina.
        s.p.su_apri_url(|_| Err("ShellExecuteW: 2".into()));
        s.p.azione_pagina("agenda", crate::moduli::pagina_agenda::IMPEGNO, &righe[0].id);
        assert_eq!((testata(&p).as_str(), chiusure.get()), ("3 impegni oggi · Il browser non si apre [Apri Google Calendar]", 0));
        let a = s.aperti.clone();
        s.p.su_apri_url(move |url| {
            a.borrow_mut().push(url.to_owned());
            Ok(())
        });
        // Un doppio clic apre una volta sola.
        s.p.azione_pagina("agenda", crate::moduli::pagina_agenda::IMPEGNO, &righe[0].id);
        s.p.azione_pagina("agenda", crate::moduli::pagina_agenda::IMPEGNO, &righe[0].id);
        assert_eq!(*s.aperti.borrow(), ["https://www.google.com/calendar/event?eid=sal"]);
        assert_eq!((testata(&p).as_str(), chiusure.get()), ("3 impegni oggi · prossimo alle 15:00 [Apri Google Calendar]", 1));
    }

    #[test]
    fn la_pagina_apre_google_calendar() {
        let (s, _p) = pagina_con(vec![]);
        s.p.casa.aggiorna_config(|c| c.google.email = "a&b=c@example.com".into());
        s.p.azione_pagina("agenda", crate::moduli::pagina_agenda::CALENDARIO, "");
        assert_eq!(*s.aperti.borrow(), ["https://calendar.google.com/calendar/?authuser=a%26b%3Dc%40example.com"]);
        // «Ricollega» e «Collega» della pagina portano alle Impostazioni, come dalla carta.
        s.p.su_apri_impostazioni(|| ());
        let _ = punto_in_attesa();
        s.p.azione_pagina("agenda", agenda::COLLEGA, "");
        assert_eq!(punto_in_attesa(), Some(PUNTO_GOOGLE));
    }

    /// Con Google finto nessun link arriva al browser: da carta, voce, riga e testata.
    #[test]
    fn in_prova_nessun_link_si_apre() {
        let t = utc(2020, 1, 13, 13, 0);
        let (s, p) = pagina_con(vec![ore("sal", "SAL", t + 300, 60)]);
        s.p.google_usa_ambiente(|n| match n {
            "ITSYHOME_GOOGLE_BASE" => Some("http://127.0.0.1:9".into()),
            "ITSYHOME_GOOGLE_TOKEN" => Some("finta-1".into()),
            crate::avvio::VAR_CARTELLA => Some("C:/prova".into()),
            _ => None,
        });
        let voce = s.voci()[0].0.clone();
        let id = p.get_agenda_righe().row_data(1).unwrap().id;
        s.p.azione(&voce, PULSANTE_APRI_EVENTO);
        s.p.azione_modulo("agenda", agenda::APRI);
        s.p.azione_pagina("agenda", crate::moduli::pagina_agenda::IMPEGNO, &id);
        s.p.azione_pagina("agenda", crate::moduli::pagina_agenda::CALENDARIO, "");
        assert!(s.aperti.borrow().is_empty());
        assert_eq!(testata(&p), "1 impegno oggi · In prova non si apre [Apri Google Calendar]");
    }

    /// H3-7: a pagina chiusa titoli e calendari non restano nel pannello.
    #[test]
    fn pagina_chiusa_svuota_i_modelli() {
        let t = utc(2020, 1, 13, 13, 0);
        for chiudi in [&(|s: &Prova, p: &crate::Pannello| {
            p.set_vista("panoramica".into());
            slint::platform::update_timers_and_animations();
            s.p.vista_cambiata(p);
        }) as &dyn Fn(&Prova, &crate::Pannello), &|s, _| s.p.pannello_chiuso()] {
            let (s, p) = pagina_con(vec![ore("sal", "SAL", t + 3600, 60)]);
            assert_eq!(titoli(&p), ["OGGI", "SAL"]);
            chiudi(&s, &p);
            assert_eq!(p.get_agenda_righe().row_count(), 0);
            assert_eq!(p.get_agenda_sintesi().titolo, "");
            // Una lettura che arriva adesso non le riscrive.
            s.p.agenda_segui(s.ora);
            assert_eq!(p.get_agenda_righe().row_count(), 0);
        }
    }

    #[test]
    fn righe_invariate_non_si_riscrivono() {
        use super::super::{PROPRIETA_SCRITTE, RIGHE_SCRITTE};
        let t = utc(2020, 1, 13, 13, 0);
        let eventi = || vec![ore("sal", "SAL", t + 3600, 60), ore("poi", "Poi", t + 9000, 60)];
        let (s, p) = pagina_con(eventi());
        let scritte = || (RIGHE_SCRITTE.replace(0), PROPRIETA_SCRITTE.replace(0));
        s.p.scrivi_pagina_agenda();
        scritte();
        s.p.scrivi_pagina_agenda();
        s.p.scrivi_pagina_agenda();
        assert_eq!(scritte(), (0, 0));
        s.legge(t, eventi());
        assert_eq!(scritte(), (0, 0), "riletta uguale");
        // Un titolo cambiato: una riga.
        s.p.google_ricomincia();
        s.legge(t, vec![ore("sal", "SAL nuovo", t + 3600, 60), ore("poi", "Poi", t + 9000, 60)]);
        assert_eq!((scritte().0 >= 1, titoli(&p)), (true, vec!["OGGI".to_owned(), "SAL nuovo".into(), "Poi".into()]));
    }

    /// Righe nuove davanti: il fuoco resta sull'impegno, e Invio apre quello.
    #[test]
    fn il_fuoco_della_pagina_segue_l_impegno() {
        use crate::test_ui::{etichetta_col_fuoco, tasto};
        use slint::platform::Key;
        let t = utc(2020, 1, 13, 13, 0);
        let (s, p) = pagina_con(vec![ore("a", "A", t + 3600, 60), ore("b", "B", t + 9000, 60)]);
        tasto(&p, Key::DownArrow);
        assert!(etichetta_col_fuoco(&p).starts_with("B, oggi"), "{}", etichetta_col_fuoco(&p));
        s.legge(t, vec![ore("0", "Prima", t + 1800, 10), ore("a", "A", t + 3600, 60), ore("b", "B", t + 9000, 60)]);
        // La riga in più nasce quando la pagina si disegna (qui: si visita).
        assert_eq!(i_slint_backend_testing::ElementHandle::find_by_element_id(&p, "RigaImpegno::titolo-el").count(), 3);
        slint::platform::update_timers_and_animations();
        assert!(etichetta_col_fuoco(&p).starts_with("B, oggi"), "{}", etichetta_col_fuoco(&p));
        tasto(&p, Key::Return);
        assert_eq!(*s.aperti.borrow(), ["https://www.google.com/calendar/event?eid=b"]);
    }

    /// M1: sparito l'impegno, il fuoco è di quello che si vede scelto, e segue lui da lì in poi.
    #[test]
    fn sparito_l_impegno_il_fuoco_segue_quello_mostrato() {
        use crate::test_ui::{etichetta_col_fuoco, tasto};
        use slint::platform::Key;
        let t = utc(2020, 1, 13, 13, 0);
        let (a, b, c) = (ore("a", "A", t + 3600, 60), ore("b", "B", t + 9000, 60), ore("c", "C", t + 86400, 60));
        let (s, p) = pagina_con(vec![a.clone(), b, c.clone()]);
        tasto(&p, Key::DownArrow);
        assert!(etichetta_col_fuoco(&p).starts_with("B, oggi"));
        let rilegge = |eventi| {
            s.p.google_ricomincia();
            s.legge(t, eventi);
            let _ = i_slint_backend_testing::ElementHandle::find_by_element_id(&p, "RigaImpegno::titolo-el").count();
            slint::platform::update_timers_and_animations();
            etichetta_col_fuoco(&p)
        };
        assert!(rilegge(vec![a.clone(), c.clone()]).starts_with("C, domani"));
        let dopo = rilegge(vec![a, ore("x", "X", t + 7200, 30), c]);
        assert!(dopo.starts_with("C, domani"), "{dopo}");
    }

    /// M5, D19: il link si ricontrolla al clic, anche se uno non ammesso fosse entrato fra gli impegni.
    #[test]
    fn il_link_si_ricontrolla_al_clic() {
        let t = utc(2020, 1, 13, 13, 0);
        let (s, p) = pagina_con(vec![ore("sal", "SAL", t + 3600, 60)]);
        let id = p.get_agenda_righe().row_data(1).unwrap().id;
        for estraneo in ["https://evil.it/x", "http://www.google.com/x", "file:///C:/Windows/notepad.exe"] {
            s.p.agenda().unwrap().eventi[0].metti_link_di_prova(estraneo);
            s.p.azione_pagina("agenda", crate::moduli::pagina_agenda::IMPEGNO, &id);
            s.p.azione_modulo("agenda", agenda::APRI);
            assert!(s.aperti.borrow().is_empty(), "{estraneo}: {:?}", s.aperti.borrow());
        }
    }

    /// Review 1, §1.6: a pagina aperta arriva un permesso. L'isola lo dice, nessun tasto della pagina lo
    /// consente, e dalla Panoramica si nega come da ogni altra pagina; poi la pagina è com'era.
    #[test]
    fn permesso_copre_la_pagina_agenda() {
        use crate::test_ui::{etichetta_col_fuoco, tasto};
        use claude_hook::Decisione;
        use slint::platform::{Key, WindowEvent};
        use slint::ComponentHandle;
        use std::sync::mpsc::TryRecvError::Empty;
        let t = utc(2020, 1, 13, 13, 0);
        let (s, p) = pagina_con(vec![EventoLetto { link: None, ..ore("sal", "SAL", t + 3600, 60) }, ore("poi", "Poi", t + 9000, 60)]);
        // Il fuoco su una riga senza link: Invio non deve fare nulla.
        tasto(&p, Key::DownArrow);
        tasto(&p, Key::UpArrow);
        assert!(etichetta_col_fuoco(&p).starts_with("SAL"));
        let prima = titoli(&p);
        let decisione = s.p.permesso_di_prova(1, "s1", 1);
        i_slint_backend_testing::mock_elapsed_time(Duration::from_secs(2));
        slint::platform::update_timers_and_animations();
        assert_eq!(p.get_tono_isola(), crate::TonoModuloUi::Aspetta, "l'isola dice che un permesso aspetta");
        assert!(matches!(s.mostra(), Mostra::Bloccante { .. }));
        assert_eq!(p.get_in_attesa(), 1);
        assert_eq!((p.get_vista().as_str(), titoli(&p)), ("agenda", prima.clone()), "la pagina non cambia sotto le dita");
        let ctrl_invio = || {
            p.window().dispatch_event(WindowEvent::KeyPressed { text: Key::Control.into() });
            tasto(&p, Key::Return);
            p.window().dispatch_event(WindowEvent::KeyReleased { text: Key::Control.into() });
        };
        s.p.arma_di_prova();
        tasto(&p, Key::Return);
        tasto(&p, Key::Space);
        ctrl_invio();
        assert_eq!(decisione.try_recv(), Err(Empty), "dalla pagina non si consente");
        assert!(s.aperti.borrow().is_empty());
        // Nella Panoramica il fuoco è su «Nega», inerte per 600 ms.
        tasto(&p, Key::Backspace);
        slint::platform::update_timers_and_animations();
        assert_eq!((p.get_vista().as_str(), etichetta_col_fuoco(&p).as_str()), ("panoramica", "Nega"));
        tasto(&p, Key::Return);
        assert_eq!(decisione.try_recv(), Err(Empty), "nei 600 ms neanche «Nega»");
        i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(700));
        slint::platform::update_timers_and_animations();
        s.p.arma_di_prova();
        // Nella riga il consenso è «Apri»: porta al permesso intero, di nuovo su «Nega». Lì Invio da solo su
        // «Consenti» non consente.
        tasto(&p, Key::RightArrow);
        assert_eq!(etichetta_col_fuoco(&p), "Apri");
        tasto(&p, Key::Return);
        for _ in 0..2 {
            let _ = i_slint_backend_testing::ElementHandle::find_by_element_id(&p, "Permesso::riquadro").count();
            i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(700));
            slint::platform::update_timers_and_animations();
        }
        s.p.arma_di_prova();
        assert_eq!(etichetta_col_fuoco(&p), "Nega");
        tasto(&p, Key::RightArrow);
        assert_eq!(etichetta_col_fuoco(&p), "Consenti");
        tasto(&p, Key::Return);
        assert_eq!(decisione.try_recv(), Err(Empty), "Invio da solo non consente");
        tasto(&p, Key::LeftArrow);
        tasto(&p, Key::Return);
        assert_eq!(decisione.try_recv(), Ok(Decisione::Nega));
        // Risolto, la pagina è com'era.
        p.set_vista("agenda".into());
        slint::platform::update_timers_and_animations();
        assert_eq!(titoli(&p), prima);
        assert_ne!(p.get_tono_isola(), crate::TonoModuloUi::Aspetta);
    }

    /// La ricerca: solo con dati buoni, e porta alla pagina.
    #[test]
    fn ricerca_prossimo_impegno() {
        let t = utc(2020, 1, 13, 13, 0);
        let (s, p) = pagina_con(vec![ore("sal", "SAL", t + 3600, 60)]);
        let trova = |testo: &str| {
            s.p.cerca(testo);
            p.get_risultati().iter().map(|r| r.titolo.to_string()).filter(|r| r.starts_with("Prossimo impegno")).collect::<Vec<_>>()
        };
        assert_eq!(trova("prossimo impegno"), ["Prossimo impegno alle 15:00"]);
        assert_eq!(trova("impegni"), ["Prossimo impegno alle 15:00"]);
        assert!(trova("luci").is_empty());
        p.set_vista("panoramica".into());
        let id = p.get_risultati().iter().find(|r| r.titolo.starts_with("Prossimo")).map(|r| r.id);
        assert!(id.is_none(), "«luci» non la mostra");
        s.p.cerca("impegno");
        let id = p.get_risultati().iter().find(|r| r.titolo.starts_with("Prossimo")).unwrap().id;
        s.p.apri_risultato(&id, false);
        assert_eq!(p.get_vista(), "agenda");
        // Google non risponde: gli ultimi dati possono essere vecchi, la risposta non c'è.
        s.giro(t + 60);
        let g = s.partita().unwrap();
        s.arriva(g, Err(ErroreGoogle::Rete));
        assert!(trova("impegno").is_empty());
    }
}
