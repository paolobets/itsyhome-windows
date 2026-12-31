//! La ricerca dell'isola nel ponte (ridisegno F5, Task 3): costruisce l'indice di ciò che l'isola
//! sa (moduli, dispositivi, collegamenti, sessioni, risposte pronte), scrive i risultati nel velo
//! del pannello e apre la destinazione scelta.
//!
//! Leggerezza (spec §3): l'indice vive solo a velo aperto — `cerca` lo ricostruisce a ogni testo
//! (poche decine di voci, nessun timer) e `ricerca_chiusa` lo butta con i risultati —, e i modelli
//! si riscrivono solo se cambiano.
//!
//! Dalla ricerca nessun comando diretto (D1): Invio su un dispositivo, una scena, una sessione o
//! una risposta **apre la pagina** del modulo con quell'elemento a fuoco; solo il collegamento si
//! lancia (come la sua card). I permessi di Claude non sono nell'indice: si decidono nella loro
//! pagina, con le regole M3.

use super::{base, luci_accese_ora, ponte, scrivi_se_cambia, Ponte};
use crate::moduli::pagina_casa::{FILTRO_ALTRO, FILTRO_PREFERITI, FILTRO_TUTTA};
use crate::moduli::casa;
use crate::pannello::icona;
use crate::ricerca::{scelta_dopo, Destinazione, Genere, Indice, Risposta, Voce};
use crate::{Pannello, RisultatoUi, TonoModuloUi};
use casa_core::types::AppEntity;
use slint::{Model, ModelRc};
use std::collections::HashSet;
use std::time::Instant;

/// Il genere come lo conosce il velo (`RisultatoUi.genere`): 0 modulo, 1 oggetto, 2 risposta,
/// 3 «Chiedi a HIRIS».
fn genere_ui(g: Genere) -> i32 {
    match g {
        Genere::Modulo => 0,
        Genere::Oggetto => 1,
        Genere::Risposta => 2,
        Genere::Hiris => 3,
    }
}

/// La riga del velo di un risultato: icona del modulo (la lampadina per una luce, le scintille per
/// HIRIS) e il nome per Narrator composto qui («Luce cucina, Cucina»).
fn risultato_ui(v: &Voce) -> RisultatoUi {
    let luce = matches!(&v.destinazione, Destinazione::Dispositivo { entity_id, .. } if entity_id.starts_with("light."));
    let nome_icona = match v.genere {
        Genere::Hiris => "hiris",
        _ if luce => "luce",
        _ => v.modulo,
    };
    // Il contesto mostrato di un dispositivo dice anche dove sta («Casa, Cucina»): il nome del modulo
    // non entra nel testo che si cerca (altrimenti «casa» le troverebbe tutte).
    let sotto = if v.genere == Genere::Oggetto && v.modulo == "casa" && !v.sotto.is_empty() { format!("Casa, {}", v.sotto) } else { v.sotto.clone() };
    // Narrator legge titolo, contesto e valore, in quest'ordine (poi, per HIRIS, il suo tasto).
    let con_valore = |base: String| if v.valore.is_empty() { base } else { format!("{base}, {}", v.valore) };
    let narratore = match v.genere {
        // Un modulo senza pagina (la Musica) porta alla sua carta nella Panoramica: niente «pagina».
        Genere::Modulo if v.destinazione == Destinazione::Modulo("panoramica") => format!("{}, carta della Panoramica", v.titolo),
        Genere::Modulo => format!("{}, pagina", v.titolo),
        Genere::Hiris => format!("{}, Ctrl Invio", con_valore(v.titolo.clone())),
        _ if sotto.is_empty() => con_valore(v.titolo.clone()),
        _ => con_valore(format!("{}, {sotto}", v.titolo)),
    };
    RisultatoUi {
        id: v.id.as_str().into(),
        genere: genere_ui(v.genere),
        icona: icona(nome_icona),
        titolo: v.titolo.as_str().into(),
        sotto: sotto.as_str().into(),
        valore: v.valore.as_str().into(),
        tono: if v.lavora { TonoModuloUi::Attivo } else { TonoModuloUi::Vuoto },
        narratore: narratore.into(),
    }
}

/// Lo stato di un dispositivo a destra della sua riga: «Accesa»/«Spenta» per una luce,
/// «Acceso»/«Spento» per un interruttore, la temperatura di un sensore o di un termostato
/// («21,5°»). Gli altri (e ciò che non risponde) non hanno valore: la riga è solo lettura.
fn valore_dispositivo(e: &AppEntity) -> String {
    use crate::moduli::casa::gradi;
    match e {
        AppEntity::Light(l) if l.base.is_available => if l.is_on { "Accesa" } else { "Spenta" }.into(),
        AppEntity::Switch(s) if s.base.is_available => if s.is_on { "Acceso" } else { "Spento" }.into(),
        AppEntity::Climate(c) if c.base.is_available => c.current_temp.map_or_else(String::new, |t| gradi(f64::from(t))),
        AppEntity::Sensor(s) if s.base.is_available && s.unit.as_deref().is_some_and(|u| u.starts_with('°')) => {
            s.value.replace(',', ".").parse::<f64>().ok().filter(|v| v.is_finite()).map_or_else(String::new, gradi)
        }
        _ => String::new(),
    }
}

impl Ponte {
    /// Il pannello appena creato: il modello dei risultati e i tre gesti del velo.
    pub(super) fn ricerca_nel_pannello(&self, p: &Pannello) {
        p.set_risultati(ModelRc::from(self.ricerca_modello.clone()));
        p.on_cerca(|testo| {
            if let Some(ponte) = ponte() {
                ponte.cerca(&testo);
            }
        });
        p.on_apri_risultato(|id, ctrl| {
            if let Some(ponte) = ponte() {
                ponte.apri_risultato(&id, ctrl);
            }
        });
        p.on_ricerca_chiusa(|| {
            if let Some(ponte) = ponte() {
                ponte.ricerca_chiusa();
            }
        });
    }

    /// Tutto ciò che la ricerca può trovare adesso: i moduli nell'ordine del registro, i dispositivi
    /// visibili (le stanze e i preferiti del menu; il catalogo nascosto no), i collegamenti, le
    /// sessioni di Claude (mai i permessi) e le risposte pronte dei moduli.
    pub(super) fn indice_ricerca(&self) -> Indice {
        let mut voci: Vec<Voce> = self
            .registro
            .borrow()
            .ordine()
            .into_iter()
            .map(|m| Voce {
                id: m.id.into(),
                genere: Genere::Modulo,
                modulo: m.id,
                titolo: m.nome.into(),
                sotto: String::new(),
                valore: String::new(),
                lavora: false,
                parole: Vec::new(),
                // Un modulo senza pagina (la Musica) porta alla Panoramica, dove sta la sua carta.
                destinazione: Destinazione::Modulo(if m.pagina { m.id } else { "panoramica" }),
            })
            .collect();
        voci.extend(self.voci_dispositivi());
        voci.extend(self.casa.con_config(|c| {
            c.collegamenti
                .iter()
                .map(|l| Voce {
                    id: format!("collegamento:{}", l.id),
                    genere: Genere::Oggetto,
                    modulo: "collegamenti",
                    titolo: l.nome.clone(),
                    sotto: "Collegamenti".into(),
                    valore: String::new(),
                    lavora: false,
                    parole: Vec::new(),
                    destinazione: Destinazione::Collegamento(l.id.clone()),
                })
                .collect::<Vec<_>>()
        }));
        voci.extend(self.voci_ricerca_agenti());
        Indice::new(voci, self.risposte_ricerca())
    }

    /// I dispositivi come la pagina Casa li mostra: quelli delle stanze (col filtro della stanza,
    /// o «Altro» senza stanza), poi i preferiti che non stanno in nessuna stanza (filtro
    /// «Preferiti») e le scene (nella fila «SCENE», visibile in «Tutta la casa»). Un'entità una
    /// volta sola.
    fn voci_dispositivi(&self) -> Vec<Voce> {
        let menu = self.menu.borrow();
        let Some(m) = menu.as_deref() else { return Vec::new() };
        let mut visti: HashSet<String> = HashSet::new();
        let mut voci = Vec::new();
        let mut aggiungi = |entity_id: &str, nome: &str, valore: String, scena: bool, filtro: &str, dove: &str| {
            if !visti.insert(entity_id.to_owned()) {
                return;
            }
            voci.push(Voce {
                id: format!("dispositivo:{entity_id}"),
                genere: Genere::Oggetto,
                modulo: "casa",
                titolo: nome.to_owned(),
                sotto: dove.to_owned(),
                valore,
                lavora: false,
                parole: Vec::new(),
                // Una scena non sta in una stanza: la sua fila c'è in ogni filtro tranne «Luci accese».
                destinazione: Destinazione::Dispositivo {
                    filtro: if scena { FILTRO_TUTTA } else { filtro }.to_owned(),
                    entity_id: entity_id.to_owned(),
                },
            });
        };
        for r in &m.rooms {
            let filtro = if r.area_id.is_empty() { FILTRO_ALTRO } else { r.area_id.as_str() };
            for e in &r.entities {
                let b = base(e);
                aggiungi(&b.entity_id, &b.name, valore_dispositivo(e), matches!(e, AppEntity::Scene(_)), filtro, &r.name);
            }
        }
        for e in &m.favorites {
            let b = base(e);
            aggiungi(&b.entity_id, &b.name, valore_dispositivo(e), matches!(e, AppEntity::Scene(_)), FILTRO_PREFERITI, "Preferiti");
        }
        for s in &m.scenes {
            aggiungi(&s.base.entity_id, &s.base.name, String::new(), true, FILTRO_TUTTA, "Scene");
        }
        voci
    }

    /// Le risposte pronte dei moduli, dagli stessi dati delle carte e delle pagine: Agenti, Casa, PC,
    /// Agenda (l'ordine dei moduli). Un dato che manca non ha riga.
    fn risposte_ricerca(&self) -> Vec<Risposta> {
        let mut r = self.risposte_ricerca_agenti();
        {
            let menu = self.menu.borrow();
            let accese = menu.as_deref().map_or(0, |m| luci_accese_ora(m, &self.ottimismo.borrow()).len());
            r.extend(casa::risposte(&self.stato.borrow(), menu.as_deref(), accese));
        }
        r.extend(self.risposte_pc());
        #[cfg(any(windows, test))]
        r.extend(self.risposte_agenda());
        #[cfg(windows)]
        r.extend(self.risposte_disco());
        r
    }

    /// Il testo del velo è cambiato (e una volta all'apertura, anche vuoto): l'indice si rifà coi dati
    /// di adesso, i risultati si riscrivono solo se cambiano e la scelta resta sulla sua voce (per id)
    /// o passa alla più vicina se sparisce (Review Focus 3).
    pub fn cerca(&self, testo: &str) {
        let indice = self.indice_ricerca();
        let nuovi = indice.cerca(testo);
        *self.ricerca.borrow_mut() = Some(indice);
        let p = self.pannello.borrow().upgrade();
        let posto = p.as_ref().map_or(0, |p| p.get_risultato_scelto().max(0) as usize);
        let prima = self.ricerca_voci.borrow().get(posto).map(|v| v.id.clone());
        let scelta = scelta_dopo(prima.as_deref(), posto, &nuovi);
        let righe = super::aggiorna_modello(&self.ricerca_modello, nuovi.iter().map(risultato_ui).collect());
        self.casa.diagnosi().conta_n(casa_core::diagnosi::Contatore::ui_righe, righe);
        *self.ricerca_voci.borrow_mut() = nuovi;
        if let Some(p) = p {
            scrivi_se_cambia(p.get_risultato_scelto(), scelta as i32, |v| p.set_risultato_scelto(v));
        }
    }

    /// Dati nuovi con il velo aperto: la ricerca si rifà sul testo di adesso, così le righe non
    /// mostrano uno stato vecchio. I modelli si riscrivono solo se cambiano (`cerca`); nessun timer;
    /// a velo chiuso non c'è indice e non si fa nulla.
    pub(super) fn ricerca_aggiorna(&self) {
        if self.ricerca.borrow().is_none() {
            return;
        }
        let Some(p) = self.pannello.borrow().upgrade() else { return };
        if p.get_ricerca_aperta() {
            self.cerca(&p.get_testo_ricerca());
        }
    }

    /// Un risultato aperto (Invio o clic: `ctrl` falso; Ctrl+Invio sulla riga «Chiedi a HIRIS»: vero).
    /// Dalla ricerca nessun comando diretto (D1): si apre la pagina con l'elemento a fuoco. Il velo
    /// lo chiude il pannello, subito dopo.
    pub fn apri_risultato(&self, id: &str, ctrl: bool) {
        let destinazione = self.ricerca_voci.borrow().iter().find(|v| v.id == id).map(|v| v.destinazione.clone());
        let Some(destinazione) = destinazione else { return };
        // Ctrl+Invio vale solo per HIRIS (§5.7).
        if ctrl && destinazione != Destinazione::Hiris {
            return;
        }
        match destinazione {
            Destinazione::Modulo(modulo) => self.apri_vista(modulo),
            Destinazione::Dispositivo { filtro, entity_id } => {
                self.apri_vista("casa");
                self.chiedi_card(&filtro, &entity_id);
            }
            Destinazione::Collegamento(id) => self.lancia_collegamento(&id),
            Destinazione::Sessione(impronta) => {
                self.apri_vista("agenti");
                self.chiedi_sessione(&impronta);
            }
            Destinazione::Hiris => self.apri_vista("hiris"),
        }
    }

    /// Il pannello aperto passa alla vista `vista` come con un clic sulla sua scheda; senza pannello
    /// (non succede a velo aperto) la vista si chiede al prossimo.
    fn apri_vista(&self, vista: &'static str) {
        // Un secondo Invio, la ripetizione del tasto o un doppio clic subito dopo l'apertura non
        // devono attivare ciò che ha il fuoco nella pagina appena aperta (D1): `velo_dal` vale per
        // ogni pagina (revisione finale di F5, I1). Per Casa riparte anche la guardia delle card
        // (600 ms), come quando la pagina passa da vuota a piena; dopo, un Invio voluto funziona.
        self.velo_dal.set(Some(Instant::now() + super::con_pagine::GUARDIA_CASA));
        if vista == "casa" {
            self.card_casa_dal.set(Instant::now() + super::con_pagine::GUARDIA_CASA);
        }
        let Some(p) = self.pannello.borrow().upgrade() else { return self.chiedi_vista(vista) };
        p.invoke_vai_alla_vista(vista.into());
        // Le pagine si aprono adesso (la richiesta di card o sessione le trova aperte); il cambio che
        // l'interfaccia notifica dopo non trova più nulla da fare.
        self.vista_cambiata(&p);
    }

    /// Il velo si è chiuso (o il pannello): l'indice e i risultati non restano in memoria.
    pub fn ricerca_chiusa(&self) {
        *self.ricerca.borrow_mut() = None;
        self.ricerca_voci.borrow_mut().clear();
        if self.ricerca_modello.row_count() > 0 {
            self.ricerca_modello.set_vec(Vec::new());
        }
    }
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::claude;
    use crate::ponte::test::{luce, menu, ponte_di_prova_con_ascoltatore, scena, Spegni};
    use crate::ponte::{PROPRIETA_SCRITTE, RIGHE_SCRITTE};
    use casa_core::eventi::{Ascoltatore, CasaEvento};
    use casa_core::types::{MenuData, SceneEntity, StanzaCatalogo, VoceCatalogo};
    use claude_hook::evento::{EventoHook, TipoEvento};
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    fn con_nome(e: AppEntity, nome: &str) -> AppEntity {
        match e {
            AppEntity::Light(mut l) => {
                l.base.name = nome.into();
                AppEntity::Light(l)
            }
            AppEntity::Scene(mut s) => {
                s.base.name = nome.into();
                AppEntity::Scene(s)
            }
            altro => altro,
        }
    }

    /// Un menu con la cucina (area «cucina») e lo studio, le luci col loro nome, e una scena.
    fn menu_di_casa() -> MenuData {
        let mut m = menu(
            vec![],
            vec![
                vec![con_nome(luce("light.forno", false), "Luce forno"), con_nome(luce("light.cucina", false), "Luce cucina")],
                vec![con_nome(luce("light.scrivania", true), "Luce scrivania")],
            ],
        );
        m.rooms[0].area_id = "cucina".into();
        m.rooms[0].name = "Cucina".into();
        m.rooms[1].area_id = "studio".into();
        m.rooms[1].name = "Studio".into();
        let AppEntity::Scene(s) = con_nome(scena("scene.cinema"), "Cinema") else { unreachable!() };
        m.scenes = vec![SceneEntity { base: s.base }];
        m
    }

    /// Un pannello vero (backend di prova) legato al ponte, come a pannello aperto.
    fn con_pannello(p: &Ponte) -> Pannello {
        let pannello = Pannello::new().unwrap();
        p.pannello_aperto(&pannello);
        p.riempi(&pannello);
        pannello
    }

    fn ponte_con_casa() -> (Spegni, Rc<Ponte>, crate::Pillola, tempfile::TempDir, Pannello) {
        let (s, p, pillola, cartella) = crate::ponte::test::ponte_di_prova();
        let pannello = con_pannello(&p);
        p.ricevi(CasaEvento::Dati(Arc::new(menu_di_casa())));
        (s, p, pillola, cartella, pannello)
    }

    fn titoli(p: &Ponte) -> Vec<String> {
        p.ricerca_voci.borrow().iter().map(|v| v.titolo.clone()).collect()
    }

    fn ids(p: &Ponte) -> Vec<String> {
        p.ricerca_voci.borrow().iter().map(|v| v.id.clone()).collect()
    }

    /// Il filtro scelto e la card col fuoco della pagina Casa, come li vede chi guarda il pannello.
    fn filtro_e_card(pannello: &Pannello) -> (String, String) {
        let filtro = pannello.get_comandi_filtri().row_data(pannello.get_comandi_filtro() as usize).map(|f| f.id.to_string());
        let card = pannello.get_comandi_card().row_data(pannello.get_comandi_fuoco() as usize).map(|c| c.id.to_string());
        (filtro.unwrap_or_default(), card.unwrap_or_default())
    }

    fn evento(sessione: &str, tipo: TipoEvento) -> EventoHook {
        EventoHook {
            sessione: sessione.into(),
            tipo,
            cartella: format!("progetto-{sessione}"),
            strumento: None,
            notifica: None,
            errore: None,
            riassunto: None,
        }
    }

    fn manda(p: &Ponte, e: EventoHook) {
        p.claude_evento(e, 0, Instant::now());
    }

    /// Un finto Claude Code collegato con le sessioni date, tutte al lavoro.
    fn con_sessioni(p: &Ponte, sessioni: &[&str]) {
        p.casa().aggiorna_config(|c| c.claude.collegato = true);
        for s in sessioni {
            manda(p, evento(s, TipoEvento::UserPromptSubmit));
        }
    }

    // ─── L'indice ────────────────────────────────────────────────────────────────

    /// Un permesso in attesa, una luce nascosta nel catalogo e una visibile: l'indice ha la visibile
    /// e la sessione (anche quella che chiede il permesso), non il permesso né la nascosta.
    #[test]
    fn indice_senza_permessi_ne_nascosti() {
        let (_s, p, _pillola, _c, _pannello) = ponte_con_casa();
        let mut m = menu_di_casa();
        m.catalogo = Arc::new(vec![StanzaCatalogo {
            area_id: "cucina".into(),
            name: "Cucina".into(),
            voci: vec![
                VoceCatalogo { entity_id: "light.cucina".into(), name: "Luce cucina".into(), kind: "light".into() },
                VoceCatalogo { entity_id: "light.nascosta".into(), name: "Luce segreta".into(), kind: "light".into() },
            ],
        }]);
        p.ricevi(CasaEvento::Dati(Arc::new(m)));
        con_sessioni(&p, &["a"]);
        let (tx, _rx) = std::sync::mpsc::channel();
        let chiesta = EventoHook {
            strumento: Some("PowerShell".into()),
            riassunto: Some("Remove-Item prova".into()),
            ..evento("a", TipoEvento::PermissionRequest)
        };
        p.claude_permesso(9_001, chiesta, Some(tx), 1, Instant::now());
        assert!(p.attese.borrow().ordinate().iter().any(|v| v.id.starts_with(claude::PREFISSO_PERMESSO)), "il permesso è fra le attese");

        p.cerca("luce");
        assert_eq!(
            titoli(&p),
            ["Luce forno", "Luce cucina", "Luce scrivania", "1 luce accesa", "Chiedi a HIRIS: «luce»"],
            "visibili sì, «Luce segreta» no (e la risposta di Casa)"
        );
        p.cerca("segreta");
        assert_eq!(titoli(&p), ["Chiedi a HIRIS: «segreta»"], "la luce nascosta non c'è");
        p.cerca("progetto");
        assert_eq!(ids(&p), [format!("sessione:{}", claude::id_sessione("a")), "hiris".to_owned()], "la sessione sì");
        for parola in ["powershell", "remove", "permesso"] {
            p.cerca(parola);
            assert_eq!(ids(&p), ["hiris"], "«{parola}»: il permesso non è nell'indice");
        }
    }

    /// Senza Claude collegato non ci sono sessioni; senza i dati della casa non ci sono dispositivi.
    #[test]
    fn senza_collegamento_ne_dati_niente_sessioni_ne_dispositivi() {
        let (_s, p, _pillola, _c) = crate::ponte::test::ponte_di_prova();
        manda(&p, evento("a", TipoEvento::UserPromptSubmit));
        p.cerca("progetto");
        assert_eq!(ids(&p), ["hiris"], "Claude non è collegato");
        *p.menu.borrow_mut() = None;
        p.cerca("luce");
        assert_eq!(ids(&p), ["hiris"], "nessun dato dalla casa");
        p.cerca("");
        // I moduli del registro (su Windows anche la Musica, G1), tranne Disco, spento di serie.
        let moduli: Vec<String> = crate::moduli::disponibili().iter().filter(|m| crate::moduli::modulo::acceso_di_serie(m.id)).map(|m| m.id.to_owned()).collect();
        assert_eq!(ids(&p), moduli, "i moduli ci sono sempre");
    }

    /// Correzioni di G1.1: un modulo senza pagina (la Musica) resta nella ricerca; aprirlo porta alla
    /// Panoramica, dove sta la sua carta, non a una pagina che non c'è.
    #[test]
    fn modulo_senza_pagina_nella_ricerca_apre_la_panoramica() {
        use crate::moduli::{AGENTI, CASA, COLLEGAMENTI, MUSICA, PC};
        use crate::ricerca::Destinazione;
        let (_s, p, _pillola, _c) = crate::ponte::test::ponte_di_prova();
        p.usa_registro(crate::moduli::registro::Registro::con_moduli(&[], &[&AGENTI, &MUSICA, &CASA, &PC, &COLLEGAMENTI]));
        p.cerca("");
        assert_eq!(ids(&p), ["agenti", "musica", "casa", "pc", "collegamenti"], "la Musica si trova");
        let destinazione = |id: &str| p.ricerca_voci.borrow().iter().find(|v| v.id == id).map(|v| v.destinazione.clone());
        assert_eq!(destinazione("musica"), Some(Destinazione::Modulo("panoramica")));
        assert_eq!(destinazione("casa"), Some(Destinazione::Modulo("casa")));
        // G1.4: Narrator non dice «pagina» per un modulo che non ne ha una.
        let narratore = |id: &str| p.ricerca_modello.iter().find(|r| r.id == id).map(|r| r.narratore.to_string());
        assert_eq!(narratore("musica").as_deref(), Some("Musica, carta della Panoramica"));
        assert_eq!(narratore("casa").as_deref(), Some("Casa, pagina"));
    }

    /// Dopo `ricerca-chiusa` (o la chiusura del pannello) l'indice non è più in memoria: né i
    /// risultati né il loro modello.
    #[test]
    fn indice_buttato_alla_chiusura() {
        let (_s, p, _pillola, _c, pannello) = ponte_con_casa();
        assert!(p.ricerca.borrow().is_none(), "prima del velo non c'è");
        // Come dall'interfaccia: il velo si apre (cerca una volta con il testo di partenza)…
        pannello.invoke_apri_ricerca("luce".into(), false);
        assert!(p.ricerca.borrow().is_some(), "aperto il velo l'indice c'è");
        assert!(!p.ricerca_voci.borrow().is_empty() && p.ricerca_modello.row_count() > 0);
        assert_eq!(pannello.get_risultati().row_count(), p.ricerca_modello.row_count());
        // …e si chiude: l'indice, i risultati e il modello se ne vanno.
        pannello.invoke_chiudi_ricerca();
        assert!(p.ricerca.borrow().is_none(), "chiuso il velo l'indice non c'è più");
        assert!(p.ricerca_voci.borrow().is_empty());
        assert_eq!(p.ricerca_modello.row_count(), 0);
        // Il pannello che si chiude col velo aperto lo butta lo stesso.
        pannello.invoke_apri_ricerca("luce".into(), false);
        assert!(p.ricerca.borrow().is_some());
        p.pannello_chiuso();
        assert!(p.ricerca.borrow().is_none());
        assert_eq!(p.ricerca_modello.row_count(), 0);
    }

    // ─── I risultati ─────────────────────────────────────────────────────────────

    /// Due `cerca` uguali di fila: il modello e la scelta si scrivono una volta sola.
    #[test]
    fn cerca_scrive_solo_se_cambia() {
        let (_s, p, _pillola, _c, pannello) = ponte_con_casa();
        let righe = RIGHE_SCRITTE.with(|c| c.get());
        p.cerca("lu");
        let (righe1, proprieta1) = (RIGHE_SCRITTE.with(|c| c.get()), PROPRIETA_SCRITTE.with(|c| c.get()));
        assert!(righe1 > righe, "la prima volta scrive il modello");
        assert_eq!(p.ricerca_modello.row_count(), 5, "tre luci, la risposta di Casa e HIRIS");
        pannello.set_risultato_scelto(2);
        p.cerca("lu");
        assert_eq!(RIGHE_SCRITTE.with(|c| c.get()), righe1, "la seconda volta nessuna riga");
        assert_eq!(PROPRIETA_SCRITTE.with(|c| c.get()), proprieta1, "e nessuna proprietà: la scelta è sulla stessa voce");
        assert_eq!(pannello.get_risultato_scelto(), 2);
        // Un testo che cambia i risultati li riscrive.
        p.cerca("cucina");
        assert!(RIGHE_SCRITTE.with(|c| c.get()) > righe1);
    }

    /// Review Focus 3: il risultato scelto sparisce (la sessione finisce) mentre il velo è aperto: la
    /// scelta passa alla riga più vicina, mai alla riga HIRIS né fuori dal modello.
    #[test]
    fn risultato_che_sparisce_sposta_la_scelta() {
        let (_s, p, _pillola, _c, pannello) = ponte_con_casa();
        con_sessioni(&p, &["a", "b", "c"]);
        p.cerca("progetto");
        assert_eq!(p.ricerca_modello.row_count(), 4, "tre sessioni e HIRIS");
        // La scelta sull'ultima sessione, che poi finisce.
        let ultima = ids(&p)[2].clone();
        pannello.set_risultato_scelto(2);
        let finita = ["a", "b", "c"].into_iter().find(|s| ultima == format!("sessione:{}", claude::id_sessione(s))).unwrap();
        manda(&p, evento(finita, TipoEvento::SessionEnd));
        p.cerca("progetto");
        assert_eq!(p.ricerca_modello.row_count(), 3, "due sessioni e HIRIS");
        assert!(!ids(&p).contains(&ultima));
        let scelta = pannello.get_risultato_scelto() as usize;
        assert_eq!(scelta, 1, "l'ultima sessione rimasta, non la riga HIRIS");
        assert_ne!(p.ricerca_modello.row_data(scelta).unwrap().genere, 3);
        // Se invece sparisce una sopra, la scelta segue la sua voce (per id), non il posto.
        pannello.set_risultato_scelto(1);
        let seguita = ids(&p)[1].clone();
        let prima = ids(&p)[0].clone();
        let finita = ["a", "b", "c"].into_iter().find(|s| prima == format!("sessione:{}", claude::id_sessione(s))).unwrap();
        manda(&p, evento(finita, TipoEvento::SessionEnd));
        p.cerca("progetto");
        assert_eq!(ids(&p)[pannello.get_risultato_scelto() as usize], seguita, "la scelta resta sulla sua voce");
    }

    // ─── L'apertura ──────────────────────────────────────────────────────────────

    /// Invio su un dispositivo: la pagina Casa sul filtro della sua stanza con la sua card a fuoco
    /// (non la prima), la luce com'era.
    #[test]
    fn invio_su_dispositivo_apre_casa_sulla_card() {
        let (_s, p, _pillola, _c, pannello) = ponte_con_casa();
        assert_eq!(pannello.get_vista(), "panoramica");
        p.cerca("luce cucina");
        assert!(ids(&p).contains(&"dispositivo:light.cucina".to_owned()), "{:?}", ids(&p));
        p.apri_risultato("dispositivo:light.cucina", false);
        assert_eq!(pannello.get_vista(), "casa");
        assert_eq!(filtro_e_card(&pannello), ("cucina".to_owned(), "light.cucina".to_owned()), "la sua stanza, la sua card");
        assert_eq!(pannello.get_comandi_fuoco(), 1, "la seconda della stanza, non la prima");
        assert_eq!(pannello.get_comandi_lato(), 1);
        assert!(p.card_richiesta.borrow().is_none(), "la richiesta vale una volta sola");
        // La luce non è stata toccata (D1): nessun tocco, nessuna attesa di conferma.
        assert!(p.ottimismo.borrow().numero("light.cucina").is_none());
        // A pagina già aperta: un'altra stanza, un'altra card.
        p.cerca("scrivania");
        p.apri_risultato("dispositivo:light.scrivania", false);
        assert_eq!(filtro_e_card(&pannello), ("studio".to_owned(), "light.scrivania".to_owned()));
        // E di nuovo la cucina, a pagina aperta, con lo stesso filtro già mostrato: il fuoco ci va.
        p.cerca("forno");
        p.apri_risultato("dispositivo:light.forno", false);
        assert_eq!(filtro_e_card(&pannello), ("cucina".to_owned(), "light.forno".to_owned()));
        p.cerca("cucina");
        p.apri_risultato("dispositivo:light.cucina", false);
        assert_eq!(filtro_e_card(&pannello), ("cucina".to_owned(), "light.cucina".to_owned()));
        // Chiuso il pannello la richiesta non resta per il prossimo.
        p.card_richiesta.borrow_mut().replace("light.forno".into());
        p.pannello_chiuso();
        assert!(p.card_richiesta.borrow().is_none());
    }

    /// Una scena (la fila «SCENE», fuori dalle card): Casa su «Tutta la casa» con la scena a fuoco.
    /// Un comando al finto HA non parte (D1): il conteggio degli esiti resta fermo.
    #[test]
    fn invio_su_scena_non_la_attiva() {
        let esiti = Arc::new(AtomicUsize::new(0));
        let conta = esiti.clone();
        let ascolta: Ascoltatore = Arc::new(move |e| {
            if matches!(e, CasaEvento::Esito { .. }) {
                conta.fetch_add(1, Ordering::SeqCst);
            }
        });
        let (_s, p, _pillola, _c) = ponte_di_prova_con_ascoltatore(None, ascolta);
        let pannello = con_pannello(&p);
        p.ricevi(CasaEvento::Dati(Arc::new(menu_di_casa())));
        // Un tocco vero arriva al servizio, che risponde «non connesso»: l'esito si conta. Così il
        // conteggio può salire e il test può fallire.
        p.tocca("light.cucina");
        aspetta(|| esiti.load(Ordering::SeqCst) == 1);
        let tocco = p.ottimismo.borrow().numero("light.cucina");
        p.cerca("cinema");
        assert_eq!(ids(&p)[0], "dispositivo:scene.cinema");
        p.apri_risultato("dispositivo:scene.cinema", false);
        assert_eq!(pannello.get_vista(), "casa");
        assert_eq!(filtro_e_card(&pannello).0, "casa.tutta", "la fila delle scene c'è in «Tutta la casa»");
        assert_eq!((pannello.get_comandi_lato(), pannello.get_fuoco_scena()), (2, 0), "la scena a fuoco");
        assert_eq!(pannello.get_comandi_scene().row_data(0).unwrap().id, "scene.cinema");
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(esiti.load(Ordering::SeqCst), 1, "la scena non parte dalla ricerca (nessun turn_on)");
        // Né una luce: nessun comando in più, nessun nuovo stato ottimistico.
        p.cerca("cucina");
        p.apri_risultato("dispositivo:light.cucina", false);
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(esiti.load(Ordering::SeqCst), 1, "la luce non parte dalla ricerca");
        assert_eq!(p.ottimismo.borrow().numero("light.cucina"), tocco);
    }

    fn aspetta(condizione: impl Fn() -> bool) {
        let fine = Instant::now() + Duration::from_secs(5);
        while !condizione() {
            assert!(Instant::now() < fine, "il servizio non ha risposto");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// Invio su una sessione: Agenti con la sua riga scelta (non la prima), senza entrare in un
    /// eventuale permesso.
    #[test]
    fn invio_su_sessione_apre_agenti_sulla_riga() {
        let (_s, p, _pillola, _c, pannello) = ponte_con_casa();
        con_sessioni(&p, &["a", "b", "c"]);
        p.cerca("progetto-b");
        let id = format!("sessione:{}", claude::id_sessione("b"));
        assert_eq!(ids(&p)[0], id);
        p.apri_risultato(&id, false);
        assert_eq!(pannello.get_vista(), "agenti");
        let righe = pannello.get_elenco_righe();
        let fuoco = pannello.get_elenco_fuoco() as usize;
        assert_eq!(righe.row_data(fuoco).unwrap().id, claude::id_sessione("b"), "la riga della sessione cercata");
        assert_ne!(fuoco, 0, "non la prima riga: il test distingue");
        assert_eq!(pannello.get_elenco_lato(), 0, "sulla riga, non nel dettaglio");
        assert!(p.sessione_richiesta.borrow().is_none(), "una volta sola");
        // A pagina già aperta: un'altra sessione.
        p.cerca("progetto-c");
        p.apri_risultato(&format!("sessione:{}", claude::id_sessione("c")), false);
        let fuoco = pannello.get_elenco_fuoco() as usize;
        assert_eq!(pannello.get_elenco_righe().row_data(fuoco).unwrap().id, claude::id_sessione("c"));
    }

    /// Invio su un collegamento: si lancia come la sua card (contatore dei lanci +1, un solo
    /// indirizzo aperto).
    #[test]
    fn invio_su_collegamento_lo_lancia() {
        let (_s, p, _pillola, _c, pannello) = ponte_con_casa();
        let aperti = Rc::new(RefCell::new(Vec::<String>::new()));
        let a = aperti.clone();
        p.su_apri_url(move |url| {
            a.borrow_mut().push(url.to_owned());
            Ok(())
        });
        assert_eq!(p.salva_collegamento("", "NAS", "nas.esempio.lan"), "");
        p.cerca("nas");
        assert_eq!(ids(&p)[0], "collegamento:nas");
        assert_eq!(p.casa.config().collegamenti[0].lanci, 0);
        // Il pannello si chiude dal gancio, fuori da questo callback.
        let chiuso = Rc::new(std::cell::Cell::new(0));
        let c = chiuso.clone();
        p.su_chiudi_pannello(move || c.set(c.get() + 1));
        p.apri_risultato("collegamento:nas", false);
        assert_eq!(aperti.borrow().len(), 1, "un solo indirizzo aperto: {:?}", aperti.borrow());
        assert!(aperti.borrow()[0].starts_with("https://nas.esempio.lan"));
        assert_eq!(p.casa.config().collegamenti[0].lanci, 1, "un lancio in più");
        assert_eq!(chiuso.get(), 1, "il pannello si chiude come dalla card");
        assert_eq!(pannello.get_vista(), "panoramica", "la pagina non cambia: il pannello si chiude");
    }

    /// Invio su una risposta pronta: apre la pagina del suo modulo.
    #[test]
    fn invio_su_risposta_apre_il_modulo() {
        let (_s, p, _pillola, _c, pannello) = ponte_con_casa();
        p.cerca("luci");
        let risposta = p.ricerca_voci.borrow().iter().find(|v| v.genere == Genere::Risposta).cloned().expect("la risposta di Casa");
        assert_eq!(risposta.titolo, "1 luce accesa", "dai dati: la scrivania");
        p.apri_risultato(&risposta.id, false);
        assert_eq!(pannello.get_vista(), "casa");
        // Un modulo: la sua pagina.
        p.cerca("collegamenti");
        p.apri_risultato("collegamenti", false);
        assert_eq!(pannello.get_vista(), "collegamenti");
        p.cerca("agenti");
        p.apri_risultato("agenti", false);
        assert_eq!(pannello.get_vista(), "agenti");
    }

    /// Ctrl+Invio sulla riga HIRIS: la vista `hiris`, inerte. Nessun comando, nessuna sessione né
    /// luce toccata, nessun file scritto. Ctrl+Invio su un'altra riga non fa niente.
    #[test]
    fn ctrl_invio_apre_hiris() {
        let (_s, p, _pillola, cartella, pannello) = ponte_con_casa();
        let file = cartella.path().join("assistente.json");
        let prima = std::fs::read_to_string(&file).ok();
        p.cerca("");
        p.apri_risultato("collegamenti", true);
        assert_eq!(pannello.get_vista(), "panoramica", "Ctrl+Invio vale solo per HIRIS");
        p.cerca("cucina");
        p.apri_risultato("dispositivo:light.cucina", true);
        assert_eq!(pannello.get_vista(), "panoramica");
        p.cerca("apri il garage");
        assert_eq!(ids(&p), ["hiris"]);
        p.apri_risultato("hiris", true);
        assert_eq!(pannello.get_vista(), "hiris");
        assert!(p.gestione.borrow().is_none(), "nessun processo avviato");
        assert!(p.ottimismo.borrow().numero("light.cucina").is_none(), "nessun comando alla luce");
        assert_eq!(std::fs::read_to_string(&file).ok(), prima, "nessun dato scritto");
        // Il testo scritto non va da nessuna parte: tornando alla Panoramica non resta nulla.
        assert!(p.card_richiesta.borrow().is_none() && p.sessione_richiesta.borrow().is_none());
        // Un id che non c'è più fra i risultati non apre niente.
        p.apri_risultato("sparito", false);
        assert_eq!(pannello.get_vista(), "hiris");
    }

    /// Un pannello mostrato (backend di prova) con la finestra attiva, per i tasti veri.
    fn mostrato(p: &Ponte) -> Pannello {
        use slint::ComponentHandle;
        let pannello = con_pannello(p);
        crate::pannello::collega_fuoco(&pannello);
        pannello.on_alt_premuto(|| false);
        pannello.set_aperto(true);
        pannello.show().unwrap();
        pannello.window().dispatch_event(slint::platform::WindowEvent::WindowActiveChanged(true));
        pannello.global::<crate::Fuochi>().set_pronti(true);
        pannello
    }

    /// C1 (D1): dopo l'apertura dal velo un secondo Invio (anche tenuto premuto) o un doppio clic
    /// sulla card non comandano né la luce né la scena cercate; dopo la guardia (600 ms) l'Invio sulla
    /// card funziona come sempre. Si contano gli esiti del servizio (ogni comando ne dà uno).
    #[test]
    fn dopo_l_apertura_un_secondo_invio_non_comanda() {
        use crate::test_ui::tasto;
        use slint::platform::Key;
        for (testo, id, scena) in [("forno", "light.forno", false), ("cinema", "scene.cinema", true)] {
            let esiti = Arc::new(AtomicUsize::new(0));
            let conta = esiti.clone();
            let ascolta: Ascoltatore = Arc::new(move |e| {
                if matches!(e, CasaEvento::Esito { .. }) {
                    conta.fetch_add(1, Ordering::SeqCst);
                }
            });
            let (_s, p, _pillola, _c) = ponte_di_prova_con_ascoltatore(None, ascolta);
            let pannello = mostrato(&p);
            p.ricevi(CasaEvento::Dati(Arc::new(menu_di_casa())));
            pannello.invoke_apri_ricerca(testo.into(), true);
            tasto(&pannello, Key::Return);
            assert_eq!(pannello.get_vista(), "casa", "{testo}");
            // Il secondo Invio (o la ripetizione del tasto) e il doppio clic subito dopo.
            tasto(&pannello, Key::Return);
            tasto(&pannello, Key::Return);
            p.tocca_card("casa", id);
            p.tocca_card("casa", id);
            std::thread::sleep(Duration::from_millis(250));
            assert_eq!(esiti.load(Ordering::SeqCst), 0, "{testo}: nessun comando nei 600 ms");
            assert!(p.ottimismo.borrow().numero(id).is_none(), "{testo}: nessuno stato ottimistico");
            // Passata la guardia l'Invio sulla card (o sulla scena) funziona come prima.
            std::thread::sleep(Duration::from_millis(450));
            tasto(&pannello, Key::Return);
            aspetta(|| esiti.load(Ordering::SeqCst) == 1);
            let _ = scena;
        }
    }

    /// I1 della revisione finale di F5: dal velo, «Collegamenti» aperto come modulo: un secondo Invio
    /// (o la sua ripetizione) nei 600 ms non lancia il primo collegamento; passata la guardia un
    /// Invio voluto lo lancia. Anche la ripetizione automatica del tasto, dopo la guardia, non lancia.
    #[test]
    fn dal_velo_collegamenti_un_secondo_invio_non_lancia() {
        use crate::test_ui::tasto;
        use slint::platform::{Key, WindowEvent};
        use slint::ComponentHandle;
        let (_s, p, _pillola, _c) = crate::ponte::test::ponte_di_prova();
        let pannello = mostrato(&p);
        let aperti = Rc::new(RefCell::new(Vec::<String>::new()));
        let a = aperti.clone();
        p.su_apri_url(move |url| {
            a.borrow_mut().push(url.to_owned());
            Ok(())
        });
        assert_eq!(p.salva_collegamento("", "NAS", "nas.esempio.lan"), "");
        pannello.invoke_apri_ricerca("collegamenti".into(), true);
        tasto(&pannello, Key::Return);
        assert_eq!(pannello.get_vista(), "collegamenti");
        tasto(&pannello, Key::Return);
        tasto(&pannello, Key::Return);
        assert!(aperti.borrow().is_empty(), "nessun collegamento nei 600 ms: {:?}", aperti.borrow());
        // Il tasto tenuto giù: la ripetizione automatica non lancia, nemmeno a guardia passata.
        std::thread::sleep(Duration::from_millis(650));
        pannello.window().dispatch_event(WindowEvent::KeyPressRepeated { text: Key::Return.into() });
        assert!(aperti.borrow().is_empty(), "la ripetizione di Invio non lancia: {:?}", aperti.borrow());
        // Un Invio voluto dopo la guardia sì.
        tasto(&pannello, Key::Return);
        assert_eq!(aperti.borrow().len(), 1, "l'Invio voluto lancia il collegamento");
    }

    /// I1 per Agenti (m6 del Task 3): dal velo, Agenti con la riga della sessione a fuoco: un secondo
    /// Invio subito non porta davanti il terminale; dopo la guardia sì.
    #[test]
    fn dal_velo_agenti_un_secondo_invio_non_apre_il_terminale() {
        use super::super::con_claude::portati_davanti_prova;
        use crate::test_ui::tasto;
        use slint::platform::Key;
        let (_s, p, _pillola, _c) = crate::ponte::test::ponte_di_prova();
        let pannello = mostrato(&p);
        con_sessioni(&p, &["a", "b"]);
        let catena = |n: u32| vec![(n, "claude.exe".to_owned()), (3, "WindowsTerminal.exe".to_owned())];
        p.claude_imposta_catena("a", catena(5));
        p.claude_imposta_catena("b", catena(6));
        portati_davanti_prova();
        pannello.invoke_apri_ricerca("progetto-b".into(), true);
        tasto(&pannello, Key::Return);
        assert_eq!(pannello.get_vista(), "agenti");
        tasto(&pannello, Key::Return);
        tasto(&pannello, Key::Return);
        assert!(portati_davanti_prova().is_empty(), "nessun terminale nei 600 ms");
        std::thread::sleep(Duration::from_millis(650));
        tasto(&pannello, Key::Return);
        assert_eq!(portati_davanti_prova(), vec![catena(6)], "l'Invio voluto porta davanti il terminale");
    }

    /// m1 della revisione finale: ogni apertura dal velo (anche HIRIS) arma la guardia dei gesti di
    /// pagina e di carta per 600 ms; `azione_voce` ha il suo test in `con_claude`.
    #[test]
    fn dal_velo_la_guardia_vale_per_ogni_azione() {
        let (_s, p, _pillola, _c, _pannello) = ponte_con_casa();
        p.cerca("zzz");
        p.apri_risultato("hiris", true);
        let adesso = Instant::now();
        // Dentro la guardia: ogni gesto è inerte (qui i gesti che non fanno altro che il lancio).
        let aperti = Rc::new(RefCell::new(Vec::<String>::new()));
        let a = aperti.clone();
        p.su_apri_url(move |url| {
            a.borrow_mut().push(url.to_owned());
            Ok(())
        });
        assert_eq!(p.salva_collegamento("", "NAS", "nas.esempio.lan"), "");
        p.tocca_card_alle("collegamenti", "nas", adesso);
        p.azione_modulo_alle("collegamenti", crate::moduli::collegamenti::APRI, adesso);
        assert!(aperti.borrow().is_empty(), "nessun lancio dentro la guardia");
        let dopo = adesso + Duration::from_millis(700);
        p.tocca_card_alle("collegamenti", "nas", dopo);
        assert_eq!(aperti.borrow().len(), 1, "dopo la guardia il tocco vale");
        assert!(p.velo_dal.get().is_some_and(|d| d > adesso));
    }

    /// I1 (decisione del coordinatore): velo aperto dal pulsante con la tastiera, Invio su un
    /// dispositivo: il fuoco va sulla card aperta, non torna al pulsante della ricerca.
    #[test]
    fn invio_dal_pulsante_porta_il_fuoco_sulla_card() {
        use crate::test_ui::{etichetta_col_fuoco, tasto};
        use slint::platform::Key;
        let (_s, p, _pillola, _c) = crate::ponte::test::ponte_di_prova();
        let pannello = mostrato(&p);
        p.ricevi(CasaEvento::Dati(Arc::new(menu_di_casa())));
        pannello.invoke_apri_ricerca("cucina".into(), true);
        // «cucina» trova le due luci della stanza: la prima è «Luce forno».
        tasto(&pannello, Key::DownArrow);
        tasto(&pannello, Key::Return);
        assert_eq!(pannello.get_vista(), "casa");
        assert!(!pannello.get_ricerca_aperta());
        slint::platform::update_timers_and_animations();
        assert_eq!(etichetta_col_fuoco(&pannello), "Luce cucina, Spenta", "la card aperta, non il pulsante «Cerca»");
    }

    /// Dall'interfaccia: il velo aperto con un testo riempie i risultati; una riga aperta (la
    /// callback di Slint) apre la pagina e il velo si chiude con l'indice.
    #[test]
    fn dal_velo_alla_pagina_e_la_chiusura() {
        let (_s, p, _pillola, _c, pannello) = ponte_con_casa();
        pannello.invoke_apri_ricerca("cucina".into(), false);
        assert!(pannello.get_ricerca_aperta());
        assert_eq!(pannello.get_risultati().row_data(0).unwrap().id, "dispositivo:light.forno");
        pannello.invoke_apri_risultato("dispositivo:light.cucina".into(), false);
        pannello.invoke_chiudi_ricerca();
        assert_eq!(pannello.get_vista(), "casa");
        assert_eq!(filtro_e_card(&pannello).1, "light.cucina");
        assert!(!pannello.get_ricerca_aperta());
        assert!(p.ricerca.borrow().is_none());
    }

    // ─── Giro grafico, Task 8: il valore a destra e la riga di HIRIS ───

    /// La riga del velo col titolo dato, com'è scritta nel pannello.
    fn riga_ui(pannello: &Pannello, titolo: &str) -> RisultatoUi {
        pannello
            .get_risultati()
            .iter()
            .find(|r| r.titolo == titolo)
            .unwrap_or_else(|| panic!("nessuna riga «{titolo}»"))
    }

    /// Un dispositivo dice il suo stato a destra («Accesa», «Spenta»), il contesto è «Casa, Cucina»
    /// (ma la ricerca continua a trovare «casa» solo nel modulo) e Narrator legge anche il valore.
    #[test]
    fn risultati_col_valore() {
        let (_s, p, _pillola, _c, pannello) = ponte_con_casa();
        pannello.invoke_apri_ricerca("luce".into(), false);
        let accesa = riga_ui(&pannello, "Luce scrivania");
        assert_eq!((accesa.valore.as_str(), accesa.sotto.as_str()), ("Accesa", "Casa, Studio"));
        assert_eq!(accesa.narratore, "Luce scrivania, Casa, Studio, Accesa");
        assert_eq!(accesa.tono, crate::TonoModuloUi::Vuoto, "l'informazione è neutra");
        let spenta = riga_ui(&pannello, "Luce forno");
        assert_eq!((spenta.valore.as_str(), spenta.sotto.as_str()), ("Spenta", "Casa, Cucina"));
        assert_eq!(spenta.narratore, "Luce forno, Casa, Cucina, Spenta");
        // «casa» non trova le luci per il nome del modulo che ora sta nel contesto mostrato.
        p.cerca("casa");
        assert_eq!(ids(&p).iter().filter(|i| i.starts_with("dispositivo:")).count(), 0, "{:?}", ids(&p));
    }

    /// Il menu di casa con un sensore, un interruttore e un termostato in cucina; Claude collegato
    /// con la sessione «a».
    fn m_clima_e_sessione(p: &Ponte) {
        use casa_core::types::{BaseEntity, ClimateEntity};
        let mut m = menu_di_casa();
        m.rooms[0].entities.push(crate::ponte::test::sensore("sensor.temp_cucina", "21.5", Some("°C")));
        m.rooms[0].entities.push(crate::ponte::test::interruttore("switch.forno", true));
        m.rooms[0].entities.push(AppEntity::Climate(ClimateEntity {
            base: BaseEntity { entity_id: "climate.sala".into(), name: "Termostato sala".into(), area_id: None, state: "heat".into(), is_available: true },
            hvac_mode: "heat".into(),
            hvac_action: None,
            hvac_modes: vec![],
            current_temp: Some(19.5),
            target_temp: None,
            target_temp_high: None,
            target_temp_low: None,
            min_temp: 7.0,
            max_temp: 35.0,
            temp_step: 0.5,
        }));
        p.ricevi(CasaEvento::Dati(Arc::new(m)));
        con_sessioni(p, &["a"]);
    }

    /// Le temperature («21,5°») e l'interruttore («Acceso»); una sessione al lavoro lo dice nel suo
    /// colore di stato, una scena e un collegamento non hanno valore.
    #[test]
    fn valori_di_sensori_sessioni_e_senza() {
        let (_s, p, _pillola, _c, pannello) = ponte_con_casa();
        m_clima_e_sessione(&p);
        pannello.invoke_apri_ricerca("".into(), false);
        p.cerca("forno");
        let forno = pannello.get_risultati().iter().find(|r| r.id == "dispositivo:switch.forno").expect("l'interruttore");
        assert_eq!((forno.valore.as_str(), forno.sotto.as_str()), ("Acceso", "Casa, Cucina"));
        assert!(forno.narratore.ends_with("Casa, Cucina, Acceso"), "{}", forno.narratore);
        p.cerca("termostato");
        assert_eq!(riga_ui(&pannello, "Termostato sala").valore, "19,5°", "la temperatura del termostato");
        p.cerca("temp");
        let valore = |t: &str| riga_ui(&pannello, t).valore.to_string();
        assert!(pannello.get_risultati().iter().any(|r| r.valore == "21,5°"), "{:?}", pannello.get_risultati().iter().map(|r| r.valore.to_string()).collect::<Vec<_>>());
        p.cerca("progetto");
        let sessione = pannello.get_risultati().iter().find(|r| r.id.starts_with("sessione:")).expect("la sessione");
        assert_eq!((sessione.valore.as_str(), sessione.tono), ("al lavoro", crate::TonoModuloUi::Attivo));
        p.cerca("cinema");
        assert_eq!(valore("Cinema"), "", "una scena non ha valore");
    }

    /// Finché HIRIS non c'è la sua riga dice «presto», in tono tenue (`Vuoto`); Ctrl+Invio apre solo
    /// la pagina inerte (nessun comando, nessun testo mandato): la guardia di 600 ms resta.
    #[test]
    fn hiris_presto_finche_non_c_e() {
        let (_s, p, _pillola, _c, pannello) = ponte_con_casa();
        pannello.invoke_apri_ricerca("luci".into(), false);
        let hiris = riga_ui(&pannello, "Chiedi a HIRIS: «luci»");
        assert_eq!(hiris.valore, "presto");
        assert_eq!(hiris.tono, crate::TonoModuloUi::Vuoto);
        assert_eq!(hiris.narratore, "Chiedi a HIRIS: «luci», presto, Ctrl Invio");
        p.apri_risultato("hiris", true);
        assert_eq!(pannello.get_vista(), "hiris", "solo la pagina inerte");
    }

    /// Dati nuovi a velo aperto: i valori delle righe si riscrivono (la luce accesa ora dice
    /// «Accesa»), ma il modello non si tocca se nulla è cambiato; a velo chiuso non si fa niente.
    #[test]
    fn dati_nuovi_riscrivono_i_valori_col_velo_aperto() {
        let (_s, p, _pillola, _c, pannello) = ponte_con_casa();
        pannello.invoke_apri_ricerca("luce".into(), false);
        assert_eq!(riga_ui(&pannello, "Luce forno").valore, "Spenta");
        let con_forno = |acceso: bool| {
            let mut m = menu_di_casa();
            m.rooms[0].entities[0] = con_nome(crate::ponte::test::luce("light.forno", acceso), "Luce forno");
            CasaEvento::Dati(Arc::new(m))
        };
        p.ricevi(con_forno(true));
        assert_eq!(riga_ui(&pannello, "Luce forno").valore, "Accesa", "il valore segue lo stato nuovo");
        // Stessi dati: nessuna riga riscritta.
        let prima = RIGHE_SCRITTE.with(|c| c.get());
        p.ricevi(con_forno(true));
        assert_eq!(RIGHE_SCRITTE.with(|c| c.get()), prima, "dati uguali: il modello resta com'è");
        // Velo chiuso: nessun indice ricostruito.
        pannello.invoke_chiudi_ricerca();
        p.ricevi(con_forno(false));
        assert!(p.ricerca.borrow().is_none() && pannello.get_risultati().row_count() == 0);
    }
}
