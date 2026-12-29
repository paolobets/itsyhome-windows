//! La Coda nel pannello (ridisegno F5, Task 5; spec §5.7): dalle voci in attesa le righe, i filtri
//! e i conteggi che l'impianto Elenco disegna. Il calcolo è di `coda` (funzioni pure); qui si
//! convertono in dati dell'interfaccia e si scrivono nei modelli, solo a Coda aperta e solo ciò che
//! cambia (le righe con un confronto di prefisso e suffisso: una riga che resta non viene ricreata,
//! e il fuoco con lei).
//!
//! Chi arriva alla Coda da fuori (la pillola, «+N», «N in attesa ›») la trova sul filtro «Tutte»,
//! col gruppo della voce scelta già aperto (`coda_riga_di_voce`).

use super::{ponte, voce_attesa_ui, Ponte};
use crate::attenzione::{Attese, Livello, Voce};
use crate::coda::{self, FiltroCoda, RigaCoda};
use crate::moduli::registro::Registro;
use crate::pillola;
use crate::{FiltroUi, Pannello, RigaCodaUi, VoceAttesaUi};
use slint::{ComponentHandle, Model, VecModel};
use std::collections::HashSet;

/// L'altezza di una riga della Coda, in punti (Giro grafico, Task 11a, 2B): l'intestazione «FATTO»
/// 24, una voce o un gruppo 32, un permesso (che tiene la sua forma, titolo e comando) 40. Sono gli
/// stessi numeri di `alto-riga` in `ui/impianti/elenco.slint`: un test li confronta.
pub(crate) const ALTO_INTESTAZIONE: f32 = 24.0;
pub(crate) const ALTO_RIGA: f32 = 32.0;
pub(crate) const ALTO_RIGA_PERMESSO: f32 = 40.0;

/// L'altezza della riga di una voce: i permessi (quelli col pulsante delicato «Consenti», come li
/// riconosce `Permessi.chiede` in Slint) sono più alti.
pub(crate) fn alto_voce(v: &Voce) -> f32 {
    // Come `Permessi.chiede` in Slint: solo uno dei primi due pulsanti.
    if v.pulsanti.iter().take(2).any(|p| p.delicato) {
        ALTO_RIGA_PERMESSO
    } else {
        ALTO_RIGA
    }
}

/// Il codice dell'icona di «Tutte» nella colonna dei filtri: nessuna (`FiltroComandi`).
const ICONA_NESSUNA: i32 = -6;

/// I filtri (`FiltroUi`): «Tutte» col totale, poi, dopo un filo, i tre livelli. Il numero in mono,
/// per Narrator «Aspetta te, 1 voce». Nessun filtro senza voci.
pub(super) fn filtri_ui(conteggi: [usize; 4]) -> Vec<FiltroUi> {
    if conteggi[0] == 0 {
        return Vec::new();
    }
    let filtro = |id: &str, nome: &str, n: usize, filo: bool| FiltroUi {
        id: id.into(),
        nome: nome.into(),
        icona: if id == "tutte" { ICONA_NESSUNA } else { 0 },
        numero: n.to_string().into(),
        filo,
        narratore: format!("{nome}, {n} {}", if n == 1 { "voce" } else { "voci" }).into(),
    };
    vec![
        filtro("tutte", "Tutte", conteggi[0], false),
        filtro("bloccante", Livello::Bloccante.parola(), conteggi[1], true),
        filtro("attenzione", Livello::Attenzione.parola(), conteggi[2], false),
        filtro("informazione", Livello::Informazione.parola(), conteggi[3], false),
    ]
}

/// Il filtro del pannello (indice) come lo intende `coda`.
fn filtro_da_indice(i: i32) -> FiltroCoda {
    match i {
        1 => FiltroCoda::Livello(Livello::Bloccante),
        2 => FiltroCoda::Livello(Livello::Attenzione),
        3 => FiltroCoda::Livello(Livello::Informazione),
        _ => FiltroCoda::Tutte,
    }
}

/// Le righe di `coda::righe` come dati dell'interfaccia, con la posizione di ognuna.
pub(super) fn righe_coda_ui(
    attese: &Attese,
    righe: &[RigaCoda],
    registro: &Registro,
    non_archiviate: &HashSet<String>,
) -> Vec<RigaCodaUi> {
    let mut y = 0.0;
    // I gruppi aperti già incontrati: le loro voci (dopo la riga del gruppo) rientrano.
    let mut aperti: Vec<(&str, Livello)> = Vec::new();
    let mut ui = Vec::with_capacity(righe.len());
    for r in righe {
        let riga = match r {
            // «FATTO» sopra le voci «Claude ha finito» (blu, «^ ^»): l'unica intestazione.
            RigaCoda::IntestazioneFatto => RigaCodaUi {
                genere: 0,
                voce: VoceAttesaUi { livello: pillola::livello_ui(Livello::Attenzione), ..Default::default() },
                titolo: "FATTO".into(),
                narratore: "Fatto".into(),
                y,
                ..Default::default()
            },
            RigaCoda::Voce { id } => {
                let Some(v) = attese.voce(id) else { continue };
                let rientrata = v.permesso.is_none()
                    && v.raggruppa_come.as_deref().is_some_and(|c| aperti.contains(&(c, v.livello)));
                let mut voce = voce_attesa_ui(v, registro, non_archiviate.contains(&v.id));
                // Un permesso dice chi chiede e cosa (A22: «my-shop vuole eseguire un comando»);
                // il comando sta sotto, in mono (lo disegna la riga). Narrator legge il titolo.
                if let Some(d) = &v.permesso {
                    // Senza i dati della sessione (la voce di prova) il titolo resta quello della voce.
                    if !d.sessione.is_empty() {
                        voce.titolo = coda::titolo_permesso(d).into();
                    }
                }
                // Il nome per Narrator della riga resta «livello · modulo» (`voce.sotto`): il segno non
                // si legge e il motivo, che la riga non mostra più, non va detto (sta nella
                // descrizione, `dettaglio`). Giro di correzione 1 del Task 11a (I1).
                RigaCodaUi {
                    genere: 1,
                    voce,
                    aperto: rientrata,
                    destinazione: destinazione_vai(v, registro).into(),
                    fatto: crate::claude::voce_e_fatto(&v.id),
                    y,
                    ..Default::default()
                }
            }
            RigaCoda::Gruppo { chiave, livello, modulo, quante, aperto } => {
                if *aperto {
                    aperti.push((chiave.as_str(), *livello));
                }
                let titolo = coda::titolo_gruppo(chiave, registro.nome(modulo), *quante);
                let membro = attese.ordinate().into_iter().find(|v| {
                    v.livello == *livello && v.raggruppa_come.as_deref() == Some(chiave.as_str())
                });
                let narratore = format!(
                    "{}, {}",
                    titolo.replacen(": ", ", ", 1),
                    if *aperto { "aperte, premi Invio per chiuderle" } else { "raggruppate, premi Invio per aprirle" }
                );
                RigaCodaUi {
                    genere: 2,
                    // L'id è la chiave di apertura: è ciò che `apri-gruppo` rimanda a Rust.
                    voce: VoceAttesaUi {
                        id: coda::chiave_apertura(chiave, *livello).into(),
                        livello: pillola::livello_ui(*livello),
                        icona: membro.map(|v| pillola::icona_fonte(v.fonte)).unwrap_or_default(),
                        ..Default::default()
                    },
                    titolo: titolo.into(),
                    quante: *quante as i32,
                    aperto: *aperto,
                    narratore: narratore.into(),
                    y,
                    ..Default::default()
                }
            }
        };
        y += match r {
            RigaCoda::IntestazioneFatto => ALTO_INTESTAZIONE,
            RigaCoda::Voce { id } => attese.voce(id).map_or(ALTO_RIGA, alto_voce),
            RigaCoda::Gruppo { .. } => ALTO_RIGA,
        };
        ui.push(riga);
    }
    ui
}

/// La vista a cui «vai» porta: quella della voce, ma non la Coda stessa (le voci di prova) e non un
/// permesso (si decide aprendolo, col suo «Apri»: nessun pulsante in più accanto a «Nega»). Un modulo
/// deve avere una pagina da aprire oggi: spento, la riga non porta da nessuna parte. Slint non ricontrolla.
fn destinazione_vai(v: &Voce, registro: &Registro) -> &'static str {
    if v.permesso.is_none() && (v.destinazione == "panoramica" || registro.ha_pagina(v.destinazione)) {
        v.destinazione
    } else {
        ""
    }
}

/// Riscrive le righe senza ricrearle quando non serve: il prefisso e il suffisso uguali (a parte la
/// posizione) restano com'erano, le righe di mezzo si riscrivono sul posto e solo il resto si
/// toglie o si inserisce. Una riga rimossa lascia il fuoco a quella che prende il suo posto.
pub(super) fn aggiorna_righe(modello: &VecModel<RigaCodaUi>, nuove: Vec<RigaCodaUi>) {
    let uguali = |a: &RigaCodaUi, b: &RigaCodaUi| RigaCodaUi { y: b.y, ..a.clone() } == *b;
    let vecchie = modello.row_count();
    let mut inizio = 0;
    while inizio < vecchie.min(nuove.len()) && modello.row_data(inizio).is_some_and(|a| uguali(&a, &nuove[inizio])) {
        inizio += 1;
    }
    let mut fine = 0;
    while fine < vecchie.min(nuove.len()) - inizio
        && modello.row_data(vecchie - 1 - fine).is_some_and(|a| uguali(&a, &nuove[nuove.len() - 1 - fine]))
    {
        fine += 1;
    }
    let (n_vecchie, n_nuove) = (vecchie - inizio - fine, nuove.len() - inizio - fine);
    let comuni = n_vecchie.min(n_nuove);
    for k in 0..comuni {
        if modello.row_data(inizio + k).as_ref() != Some(&nuove[inizio + k]) {
            modello.set_row_data(inizio + k, nuove[inizio + k].clone());
        }
    }
    for _ in comuni..n_vecchie {
        modello.remove(inizio + comuni);
    }
    for k in comuni..n_nuove {
        modello.insert(inizio + k, nuove[inizio + k].clone());
    }
    // La posizione delle righe dopo quelle toccate (cambia se una riga prima è sparita o arrivata).
    for (k, riga) in nuove.iter().enumerate().skip(nuove.len() - fine) {
        if modello.row_data(k).as_ref() != Some(riga) {
            modello.set_row_data(k, riga.clone());
        }
    }
}

impl Ponte {
    /// Collega i gesti della Coda del pannello: un filtro scelto, un gruppo aperto o chiuso, dove
    /// sta una voce fra le righe (`riga-di-voce` per chi entra da fuori, `indice-voce` per il
    /// permesso aperto che segue il suo id).
    pub(super) fn coda_callback(&self, p: &Pannello) {
        p.on_scegli_filtro_coda(|i| {
            if let Some(ponte) = ponte() {
                ponte.coda_scegli_filtro(i);
            }
        });
        p.on_apri_gruppo(|chiave| {
            if let Some(ponte) = ponte() {
                ponte.coda_apri_gruppo(&chiave);
            }
        });
        let debole = p.as_weak();
        p.on_riga_di_voce(move |i| ponte().map_or(-1, |ponte| ponte.coda_riga_di_voce(i, debole.upgrade().as_ref())));
        p.on_indice_voce(|id| ponte().map_or(-1, |ponte| ponte.coda_indice_riga(&id)));
    }

    /// Righe, filtri e totale nei modelli e nel pannello (solo ciò che cambia).
    pub(crate) fn coda_scrivi(&self) {
        let pannello = self.pannello.borrow().upgrade();
        self.coda_scrivi_su(pannello.as_ref());
    }

    fn coda_scrivi_su(&self, p: Option<&Pannello>) {
        let (righe, filtri, totale) = {
            let attese = self.attese.borrow();
            let registro = self.registro.borrow();
            let non_archiviate = self.non_archiviate.borrow();
            let conteggi = coda::conteggi(&attese);
            let righe = coda::righe(&attese, self.filtro_coda.get(), &self.aperti_coda.borrow());
            (righe_coda_ui(&attese, &righe, &registro, &non_archiviate), filtri_ui(conteggi), conteggi[0] as i32)
        };
        aggiorna_righe(&self.modello_coda, righe);
        super::aggiorna_modello(&self.filtri_coda, filtri);
        if let Some(p) = p {
            if p.get_totale_coda() != totale {
                p.set_totale_coda(totale);
            }
        }
    }

    /// La Coda si chiude (altra vista, pannello chiuso): il filtro e i gruppi aperti si
    /// dimenticano, i modelli si svuotano (niente righe in memoria a Coda chiusa).
    pub(crate) fn coda_chiusa(&self) {
        self.filtro_coda.set(FiltroCoda::Tutte);
        self.aperti_coda.borrow_mut().clear();
        aggiorna_righe(&self.modello_coda, Vec::new());
        super::aggiorna_modello(&self.filtri_coda, Vec::new());
        if let Some(p) = self.pannello.borrow().upgrade() {
            if p.get_totale_coda() != -1 {
                p.set_totale_coda(-1);
            }
            if p.get_filtro_coda() != 0 {
                p.set_filtro_coda(0);
            }
        }
    }

    /// Un filtro scelto (0 «Tutte», 1..3 i livelli).
    fn coda_scegli_filtro(&self, i: i32) {
        let nuovo = filtro_da_indice(i);
        if self.filtro_coda.replace(nuovo) != nuovo {
            self.coda_scrivi();
        }
    }

    /// Un gruppo si apre o si chiude (`chiave` è la chiave di apertura «chiave|livello»).
    fn coda_apri_gruppo(&self, chiave: &str) {
        {
            let mut aperti = self.aperti_coda.borrow_mut();
            if !aperti.remove(chiave) {
                aperti.insert(chiave.to_owned());
            }
        }
        self.coda_scrivi();
    }

    /// Dove sta la voce `id` fra le righe della Coda (-1: non c'è, o è dentro un gruppo chiuso).
    pub(crate) fn coda_indice_riga(&self, id: &str) -> i32 {
        crate::pannello::indice_riga_voce(&*self.modello_coda, id)
    }

    /// La riga della voce `i` (il suo posto fra le voci in attesa) per chi entra nella Coda da fuori:
    /// filtro «Tutte», il gruppo della voce aperto se era chiuso, le righe già scritte (la Coda
    /// non è ancora la vista: lo diventa subito dopo). -1 se la voce non c'è più.
    fn coda_riga_di_voce(&self, i: i32, p: Option<&Pannello>) -> i32 {
        let Some(voce) = usize::try_from(i).ok().and_then(|i| self.attese.borrow().ordinate().get(i).map(|v| chiave_voce(v))) else {
            return -1;
        };
        self.filtro_coda.set(FiltroCoda::Tutte);
        if let Some(p) = p {
            if p.get_filtro_coda() != 0 {
                p.set_filtro_coda(0);
            }
        }
        if let Some(chiave) = voce.apertura {
            self.aperti_coda.borrow_mut().insert(chiave);
        }
        self.coda_scrivi_su(p);
        self.coda_indice_riga(&voce.id)
    }
}

/// Di una voce, ciò che serve a trovarla nella Coda: l'id e, se sta in un gruppo, la sua chiave
/// di apertura (un permesso non si raggruppa).
struct ChiaveVoce {
    id: String,
    apertura: Option<String>,
}

fn chiave_voce(v: &Voce) -> ChiaveVoce {
    let apertura = match (&v.raggruppa_come, &v.permesso) {
        (Some(c), None) => Some(coda::chiave_apertura(c, v.livello)),
        _ => None,
    };
    ChiaveVoce { id: v.id.clone(), apertura }
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::attenzione::{self, test::voce, DatiPermesso, Fonte};
    use crate::ponte::test::ponte_di_prova;
    use std::time::{Duration, Instant};

    fn notifica(id: &str, livello: Livello, creata: Instant) -> Voce {
        Voce {
            fonte: Fonte::Casa,
            destinazione: "casa",
            raggruppa_come: Some(attenzione::RAGGRUPPA_NOTIFICA.into()),
            ..voce(id, livello, creata)
        }
    }

    fn permesso(id: &str, creata: Instant) -> Voce {
        Voce {
            fonte: Fonte::Claude,
            destinazione: "agenti",
            permesso: Some(DatiPermesso::default()),
            // I pulsanti di un permesso vero: «Nega» e il delicato «Consenti» (la sua riga è più alta).
            pulsanti: vec![attenzione::Pulsante::new("nega", "Nega"), attenzione::Pulsante::delicato("consenti", "Consenti")],
            // Un permesso con la chiave di gruppo: non si raggruppa comunque.
            raggruppa_come: Some(attenzione::RAGGRUPPA_NOTIFICA.into()),
            ..voce(id, Livello::Bloccante, creata)
        }
    }

    #[test]
    fn filtri_con_i_numeri_e_i_nomi_per_narrator() {
        let f = filtri_ui([9, 1, 3, 5]);
        let nomi: Vec<_> = f.iter().map(|f| (f.nome.to_string(), f.numero.to_string(), f.narratore.to_string(), f.filo)).collect();
        assert_eq!(
            nomi,
            [
                ("Tutte".into(), "9".into(), "Tutte, 9 voci".into(), false),
                ("Aspetta te".into(), "1".into(), "Aspetta te, 1 voce".into(), true),
                ("Guarda presto".into(), "3".into(), "Guarda presto, 3 voci".into(), false),
                ("Quando vuoi".into(), "5".into(), "Quando vuoi, 5 voci".into(), false),
            ]
        );
        assert!(filtri_ui([0, 0, 0, 0]).is_empty(), "senza voci nessun filtro");
    }

    #[test]
    fn righe_posizioni_e_gruppo() {
        let t = Instant::now();
        let mut a = Attese::default();
        a.metti(permesso("p", t));
        for (i, n) in ["n1", "n2", "n3"].iter().enumerate() {
            a.metti(notifica(n, Livello::Informazione, t + Duration::from_secs(i as u64)));
        }
        let registro = Registro::nuovo(&[]);
        let nessuna = HashSet::new();
        let chiusi = HashSet::new();
        let r = coda::righe(&a, FiltroCoda::Tutte, &chiusi);
        let ui = righe_coda_ui(&a, &r, &registro, &nessuna);
        let forma: Vec<_> = ui.iter().map(|r| (r.genere, r.y)).collect();
        // Nessuna intestazione di livello (2B): il permesso (40, tiene la sua forma) e il gruppo (32).
        assert_eq!(forma, [(1, 0.0), (2, 40.0)]);
        assert_eq!(ui[0].destinazione, "", "un permesso non ha «vai»");
        assert_eq!(ui[1].titolo, "Notifiche di Casa: 3 avvisi");
        assert_eq!(ui[1].narratore, "Notifiche di Casa, 3 avvisi, raggruppate, premi Invio per aprirle");
        assert_eq!(ui[1].voce.id, "casa.notifica|2", "la chiave di apertura");
        // Aperto: le sue tre voci sotto, rientrate, con «vai» a Casa, alte 32.
        let aperti: HashSet<String> = ["casa.notifica|2".to_owned()].into();
        let r = coda::righe(&a, FiltroCoda::Tutte, &aperti);
        let ui = righe_coda_ui(&a, &r, &registro, &nessuna);
        assert_eq!(ui.len(), 5);
        assert!(ui[1].aperto && ui[1].narratore.ends_with("aperte, premi Invio per chiuderle"));
        assert!(ui[2..].iter().all(|r| r.genere == 1 && r.aperto && r.destinazione == "casa"));
        assert_eq!(ui.iter().map(|r| r.y).collect::<Vec<_>>(), [0.0, 40.0, 72.0, 104.0, 136.0]);
        assert!(!ui[0].aperto, "il permesso non rientra");
    }

    /// Giro di correzione 1 (I2, bozza 3A): con un permesso (la voce al posto dell'orologio) e altre
    /// voci il contatore della riga alta dice «1 ti aspetta» in ambra, per il percorso vero
    /// (`metti_voce` → `scrivi_moduli_in_attesa`), e Narrator legge tutti i livelli.
    #[test]
    fn il_contatore_conta_anche_la_voce_bloccante_mostrata() {
        let (_s, ponte, _pillola, _c) = ponte_di_prova();
        let p = Pannello::new().expect("pannello");
        ponte.riempi(&p);
        ponte.pannello_aperto(&p);
        let t = Instant::now();
        ponte.metti_voce(permesso("claude.permesso.1", t), false);
        assert_eq!((p.get_attesa_testo().as_str(), p.get_attesa_livello()), ("1 ti aspetta", crate::LivelloUi::Bloccante));
        ponte.metti_voce(notifica("n1", Livello::Informazione, t), false);
        ponte.metti_voce(notifica("n2", Livello::Informazione, t + Duration::from_secs(1)), false);
        assert_eq!(p.get_attesa_testo().as_str(), "1 ti aspetta", "il livello più alto, anche con altre voci");
        assert_eq!(p.get_attesa_nome().as_str(), "In attesa: 1 ti aspetta, 2 quando vuoi");
        assert_eq!(p.get_in_attesa(), 3);
        let ambra = crate::test_ui::colore_del_token_rgb("caldo-1");
        assert_eq!(p.get_attesa_colore(), slint::Color::from_rgb_u8(ambra.0, ambra.1, ambra.2));
    }

    /// Le altezze che Rust usa per la posizione `y` sono quelle di `alto-riga` in `elenco.slint`
    /// (24, 40, 32): se cambiano da una parte sola le righe si sovrapporrebbero o si staccherebbero.
    #[test]
    fn altezze_di_rust_e_di_slint_uguali() {
        let slint = std::fs::read_to_string(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("ui/impianti/elenco.slint")).expect("elenco.slint");
        let compatto: String = slint.split_whitespace().collect::<Vec<_>>().join(" ");
        let atteso = format!(
            "return r.genere == 0 ? {}px : r.genere == 1 && Permessi.chiede(r.voce) ? {}px : {}px;",
            ALTO_INTESTAZIONE, ALTO_RIGA_PERMESSO, ALTO_RIGA
        );
        assert!(compatto.contains(&atteso), "alto-riga di Slint non è più quello di Rust: {atteso}");
    }

    /// Le righe di un livello solo: una per voce, ognuna 32 sotto l'altra. È ciò che riproduce
    /// `test_ui::righe_coda_da_voci` per i test dei permessi (UI senza ponte).
    #[test]
    fn un_livello_solo_non_ha_intestazioni() {
        let t = Instant::now();
        let mut a = Attese::default();
        for (i, n) in ["a", "b", "c"].iter().enumerate() {
            a.metti(voce(n, Livello::Bloccante, t + Duration::from_secs(i as u64)));
        }
        let r = coda::righe(&a, FiltroCoda::Livello(Livello::Bloccante), &HashSet::new());
        let ui = righe_coda_ui(&a, &r, &Registro::nuovo(&[]), &HashSet::new());
        assert_eq!(ui.iter().map(|r| (r.genere, r.y)).collect::<Vec<_>>(), [(1, 0.0), (1, 32.0), (1, 64.0)]);
    }

    /// I test dei permessi della Coda non hanno un ponte: le loro righe le fa `test_ui::righe_coda_da_voci`
    /// (una riga per voce). Qui si controlla che sia ESATTAMENTE ciò che farebbe il ponte per quelle
    /// voci quando non ci sono gruppi: genere 1, una riga per voce, stesso ordine, stesse posizioni
    /// (40 un permesso, 32 le altre), anche per un permesso. Se il ponte cambia, l'helper
    /// non può restare indietro senza che questo fallisca.
    #[test]
    fn l_helper_dei_test_come_il_ponte() {
        let t = Instant::now();
        let mut a = Attese::default();
        a.metti(permesso("claude.permesso.1", t));
        a.metti(Voce { pulsanti: vec![attenzione::Pulsante::new("ok", "Ok")], ..voce("b", Livello::Bloccante, t + Duration::from_secs(1)) });
        a.metti(voce("c", Livello::Bloccante, t + Duration::from_secs(2)));
        let registro = Registro::nuovo(&[]);
        let non = HashSet::new();
        let r = coda::righe(&a, FiltroCoda::Livello(Livello::Bloccante), &HashSet::new());
        let dal_ponte = righe_coda_ui(&a, &r, &registro, &non);
        assert_eq!(dal_ponte.len(), 3);
        let voci: Vec<_> = dal_ponte.iter().map(|r| r.voce.clone()).collect();
        let dall_helper = crate::test_ui::righe_coda_da_voci_con_y(&voci);
        assert_eq!(dall_helper, dal_ponte, "l'helper dei test e il ponte devono dare le stesse righe");
        // Per recenza: «c», «b», il permesso per ultimo; il permesso è alto 40 (lo prova
        // `righe_posizioni_e_gruppo`), qui sotto di lui non c'è nulla.
        assert_eq!(dal_ponte.iter().map(|r| r.voce.id.to_string()).collect::<Vec<_>>(), ["c", "b", "claude.permesso.1"]);
        assert_eq!(dal_ponte.iter().map(|r| r.y).collect::<Vec<_>>(), [0.0, 32.0, 64.0]);
        // Con «Tutte» il ponte non aggiunge nulla (nessuna intestazione di livello, solo bloccanti).
        let r = coda::righe(&a, FiltroCoda::Tutte, &HashSet::new());
        let tutte: Vec<RigaCodaUi> = righe_coda_ui(&a, &r, &registro, &non);
        let forma = |v: &[RigaCodaUi]| v.iter().map(|r| (r.genere, r.voce.id.to_string(), r.y)).collect::<Vec<_>>();
        assert_eq!(forma(&tutte), forma(&dal_ponte));
        // La sola cosa che l'helper non sa è «vai» (i test dei permessi non ne hanno): una voce di Casa
        // ne ha uno, il resto della riga è uguale.
        let mut con_casa = Attese::default();
        con_casa.metti(Voce { fonte: Fonte::Casa, destinazione: "casa", ..voce("k", Livello::Bloccante, t) });
        let r = coda::righe(&con_casa, FiltroCoda::Livello(Livello::Bloccante), &HashSet::new());
        let ui = righe_coda_ui(&con_casa, &r, &registro, &non);
        assert_eq!(ui[0].destinazione, "casa");
        let senza = RigaCodaUi { destinazione: Default::default(), ..ui[0].clone() };
        assert_eq!(senza, crate::test_ui::righe_coda_da_voci_con_y(&[ui[0].voce.clone()])[0]);
    }

    /// La Coda come la scrive il ponte per queste voci, sul filtro «Tutte».
    fn righe_di(voci: Vec<Voce>) -> Vec<RigaCodaUi> {
        let mut a = Attese::default();
        for v in voci {
            a.metti(v);
        }
        let r = coda::righe(&a, FiltroCoda::Tutte, &HashSet::new());
        righe_coda_ui(&a, &r, &Registro::nuovo(&[]), &HashSet::new())
    }

    /// Un permesso vero (`claude::voce_permesso`) di una sessione «my-shop».
    fn permesso_vero(id: u64, comando: &str, t: Instant) -> Voce {
        use claude_hook::evento::{EventoHook, TipoEvento};
        let e = EventoHook {
            sessione: "s".into(),
            tipo: TipoEvento::PermissionRequest,
            cartella: "my-shop".into(),
            strumento: Some("PowerShell".into()),
            notifica: None,
            errore: None,
            riassunto: Some(comando.into()),
        };
        crate::claude::voce_permesso(id, &e, "", t, 0)
    }

    /// Giro grafico, A22: la riga del permesso dice chi chiede e cosa («my-shop vuole eseguire un
    /// comando»); il comando intero resta nei dati divisi, da cui la riga lo disegna in mono. La
    /// voce (pillola, Panoramica) conserva il suo titolo di sempre.
    #[test]
    fn voce_permesso_dice_chi() {
        let t = Instant::now();
        let v = permesso_vero(1, "npm test -- checkout", t);
        assert_eq!(v.titolo, "Claude chiede: Comando npm test -- checkout", "il titolo della voce non cambia");
        // (Dal Task 11a la Coda non ha più l'intestazione di livello: il permesso è la prima riga.)
        let ui = righe_di(vec![v]);
        assert_eq!(ui[0].voce.titolo, "my-shop vuole eseguire un comando");
        assert_eq!(ui[0].voce.permesso.comando, "npm test -- checkout", "il comando sta sotto, nei dati divisi");
        assert_eq!(ui[0].voce.sotto, "Aspetta te · Agenti", "il nome per Narrator ha ancora livello e modulo");
        // Un permesso senza la sessione (la voce di prova) tiene il titolo della voce.
        let ui = righe_di(vec![Voce { titolo: "Avviso di prova".into(), ..permesso("claude.permesso.2", t) }]);
        assert_eq!(ui[0].voce.titolo, "Avviso di prova");
    }

    /// Giro grafico, A2: i pulsanti del permesso nella Coda restano quelli di prima (Nega non
    /// delicato, Consenti delicato). Dal Task 11a la Coda non ha più un «primario» bianco.
    #[test]
    fn i_pulsanti_del_permesso_restano_quelli_di_prima() {
        use attenzione::Pulsante;
        let t = Instant::now();
        let con = |id: &str, livello, s: u64, pulsanti: Vec<Pulsante>| Voce {
            fonte: Fonte::Claude,
            destinazione: "agenti",
            pulsanti,
            ..voce(id, livello, t + Duration::from_secs(s))
        };
        let apri = || Pulsante::new("terminale", "Apri il terminale");
        let toglie = || Pulsante::new(attenzione::PULSANTE_HO_CAPITO, coda::VERBO_TOGLI);
        let voci = vec![
            con("i1", Livello::Informazione, 1, vec![toglie()]),
            con("i2", Livello::Informazione, 2, vec![toglie()]),
            con("claude.0123456789abcdef.fatto", Livello::Informazione, 3, vec![apri(), toglie()]),
            con("claude.aspetta", Livello::Attenzione, 0, vec![apri()]),
        ];
        let mut con_permesso = voci;
        con_permesso.push(permesso_vero(1, "ls", t));
        let ui = righe_di(con_permesso);
        let p = ui.iter().find(|r| r.voce.id == "claude.permesso.1").expect("il permesso");
        let pulsanti: Vec<_> = p.voce.pulsanti.iter().map(|b| (b.testo.to_string(), b.delicato)).collect();
        assert_eq!(pulsanti, [("Nega".to_owned(), false), ("Consenti".to_owned(), true)], "Nega e Consenti come prima");
    }

    /// Giro grafico, A3: la voce «Claude ha finito» di Agenti ha il segno «^ ^» (`fatto`) e l'icona
    /// `>_` del modulo, la stessa di tutte le voci di Claude; le altre non hanno il segno.
    #[test]
    fn claude_ha_finito_segno_fatto_icona_agenti() {
        use crate::claude::{voce_e_fatto, voce_sessione};
        use claude_hook::evento::{EventoHook, TipoEvento};
        use claude_hook::sessioni::Sessioni;
        let t = Instant::now();
        // Le voci vere di due sessioni: una ha finito, l'altra aspetta.
        let voce_di = |sessione: &str, tipo| {
            let e = EventoHook {
                sessione: sessione.into(),
                tipo,
                cartella: "my-shop".into(),
                strumento: None,
                notifica: None,
                errore: None,
                riassunto: None,
            };
            let mut s = Sessioni::new();
            s.ricevi(&e, t);
            voce_sessione(s.elenco()[0], t).expect("la sessione ha una voce")
        };
        let fatto = voce_di("a", TipoEvento::Stop);
        let aspetta = voce_di("b", TipoEvento::PermissionRequest);
        assert!(voce_e_fatto(&fatto.id) && !voce_e_fatto(&aspetta.id));
        assert!(!voce_e_fatto("claude.permesso.1") && !voce_e_fatto("casa.notifica.x.fatto"));
        let (id_fatto, id_aspetta) = (fatto.id.clone(), aspetta.id.clone());
        let livello_fatto = fatto.livello.parola();
        assert!(coda::motivo(&fatto).is_some(), "la voce di prova ha un motivo («Ha finito di rispondere»)");
        let ui = righe_di(vec![fatto, aspetta]);
        let riga = |id: &str| ui.iter().find(|r| r.voce.id == id).expect("la riga");
        let (f, a) = (riga(&id_fatto), riga(&id_aspetta));
        assert!(f.fatto && !a.fatto, "il segno è solo di «ha finito»");
        let agenti = crate::pannello::icona("agenti");
        assert_eq!(f.voce.icona, agenti, "l'icona di Agenti, `>_`");
        assert_eq!(a.voce.icona, agenti, "la stessa per tutte le voci di Claude");
        // I1: con un motivo il nome per Narrator dice comunque il livello («livello · modulo»), non il
        // motivo (la riga non lo mostra più); il motivo resta nel dettaglio, la descrizione.
        assert_eq!(f.voce.sotto, format!("{livello_fatto} · Agenti"));
        assert!(f.voce.dettaglio.starts_with("Ha finito di rispondere"), "il motivo nella descrizione: {}", f.voce.dettaglio);
    }

    #[test]
    fn aggiorna_righe_non_ricrea_quelle_che_restano() {
        let riga = |id: &str, y: f32| RigaCodaUi {
            genere: 1,
            voce: VoceAttesaUi { id: id.into(), ..Default::default() },
            y,
            ..Default::default()
        };
        let modello = VecModel::from(vec![riga("a", 0.0), riga("b", 32.0), riga("c", 64.0)]);
        // Sparisce la prima: «b» e «c» salgono (cambia solo la posizione).
        aggiorna_righe(&modello, vec![riga("b", 0.0), riga("c", 32.0)]);
        let ids: Vec<_> = modello.iter().map(|r| (r.voce.id.to_string(), r.y)).collect();
        assert_eq!(ids, [("b".into(), 0.0), ("c".into(), 32.0)]);
        // Una nuova in coda e una cambiata nel mezzo.
        aggiorna_righe(&modello, vec![riga("b", 0.0), riga("x", 32.0), riga("d", 64.0)]);
        let ids: Vec<_> = modello.iter().map(|r| r.voce.id.to_string()).collect();
        assert_eq!(ids, ["b", "x", "d"]);
        aggiorna_righe(&modello, Vec::new());
        assert_eq!(modello.row_count(), 0);
    }

    /// F6: «vai» c'è solo se il modulo ha una pagina oggi (la scheda non conta); spento a Coda aperta, la
    /// riga lo perde subito. La Panoramica non è un modulo e resta.
    #[test]
    fn destinazione_solo_verso_una_pagina() {
        let (_s, ponte, _pillola, _c) = ponte_di_prova();
        let mut moduli = crate::moduli::prove(8);
        moduli.extend([&crate::moduli::FOCUS, &crate::moduli::MUSICA]);
        ponte.usa_registro(Registro::con_moduli(&[], &moduli));
        let p = Pannello::new().expect("pannello");
        ponte.riempi(&p);
        ponte.pannello_aperto(&p);
        let t = Instant::now();
        for (i, d) in ["prova8", "focus", "musica", "agenda", "panoramica", "coda"].into_iter().enumerate() {
            ponte.metti_voce(Voce { destinazione: d, ..voce(d, Livello::Attenzione, t - Duration::from_secs(i as u64)) }, false);
        }
        ponte.vista_coda(true);
        let vai = || -> Vec<String> { ponte.modello_coda.iter().map(|r| r.destinazione.to_string()).collect() };
        assert_eq!(vai(), ["prova8", "focus", "", "", "panoramica", ""], "senza pagina, spento o la Coda stessa: niente");
        ponte.cambia_modulo_attivo("focus", false);
        assert_eq!(vai(), ["prova8", "", "", "", "panoramica", ""]);
    }

    #[test]
    fn la_coda_si_scrive_solo_aperta_e_si_butta_chiudendo() {
        let (_s, ponte, _pillola, _c) = ponte_di_prova();
        let p = Pannello::new().expect("pannello");
        ponte.riempi(&p);
        ponte.pannello_aperto(&p);
        let t = Instant::now();
        ponte.metti_voce(voce("a", Livello::Bloccante, t), false);
        assert_eq!(ponte.modello_coda.row_count(), 0, "Coda chiusa: niente righe");
        ponte.vista_coda(true);
        // Una voce; filtri e totale scritti (nessuna intestazione di livello).
        assert_eq!(ponte.modello_coda.row_count(), 1);
        assert_eq!((p.get_totale_coda(), ponte.filtri_coda.row_count()), (1, 4));
        ponte.metti_voce(voce("b", Livello::Attenzione, t), false);
        assert_eq!((ponte.modello_coda.row_count(), p.get_totale_coda()), (2, 2));
        // Un filtro di livello: solo le voci di quel livello.
        p.invoke_scegli_filtro_coda(2);
        assert_eq!(ponte.modello_coda.row_count(), 1);
        ponte.vista_coda(false);
        assert_eq!((ponte.modello_coda.row_count(), ponte.filtri_coda.row_count(), p.get_totale_coda()), (0, 0, -1));
        ponte.vista_coda(true);
        assert_eq!(ponte.modello_coda.row_count(), 2, "il filtro riparte da «Tutte»");
    }

    #[test]
    fn da_fuori_si_arriva_su_tutte_col_gruppo_della_voce_aperto() {
        let (_s, ponte, _pillola, _c) = ponte_di_prova();
        let p = Pannello::new().expect("pannello");
        ponte.riempi(&p);
        ponte.pannello_aperto(&p);
        let t = Instant::now();
        for (i, n) in ["n1", "n2", "n3"].iter().enumerate() {
            ponte.metti_voce(notifica(n, Livello::Informazione, t + Duration::from_secs(i as u64)), false);
        }
        // La più vecchia è la terza fra le voci ordinate: dentro il gruppo chiuso.
        let riga = ponte.coda_riga_di_voce(2, Some(&p));
        let id: Vec<_> = ponte.modello_coda.iter().map(|r| (r.genere, r.voce.id.to_string())).collect();
        assert_eq!(id.len(), 4, "gruppo aperto e le sue tre voci: {id:?}");
        assert_eq!(riga, 3, "la voce sta all'ultimo posto, il gruppo si è aperto");
        // Con un filtro di livello scelto, da fuori si riparte da «Tutte».
        ponte.vista_coda(true);
        p.set_filtro_coda(1);
        p.invoke_scegli_filtro_coda(1);
        assert_eq!(ponte.modello_coda.row_count(), 0, "nessuna voce «aspetta te»");
        assert_eq!(ponte.coda_riga_di_voce(0, Some(&p)), 1, "da «Tutte»: la più recente, sotto il gruppo");
        assert_eq!(p.get_filtro_coda(), 0);
        assert_eq!(ponte.coda_riga_di_voce(99, Some(&p)), -1, "una voce che non c'è");
    }
}
