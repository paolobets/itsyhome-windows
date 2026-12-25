//! Le regole degli avvisi nel ponte (H2, Task 3): le regole stanno in memoria (D14) e si
//! ricalcolano dalla configurazione all'avvio e a ogni modifica (Task 5). Il ponte le usa in
//! `metti_voce_tipo` (che cosa fa una voce nuova) e in `scegli_pillola` (fatti e tipi ammessi).
//! Il suono dei fatti (Task 4) passa da `avvisa_fatto`, con lo stesso `Suonatore` delle voci.

use super::Ponte;
use crate::avvisi::{self, ContestoAvviso, Regole, TipoAvviso};
use std::time::Instant;

impl Ponte {
    /// Rilegge le regole dalla configurazione (`config.avvisi`) e le tiene in `regole_avvisi`.
    /// Valgono dalla voce successiva: le voci già in attesa tengono il loro accanto (D2).
    pub(crate) fn regole_avvisi_ricalcola(&self) {
        let regole = self.casa.con_config(|c| Regole::da_config(&c.avvisi));
        *self.regole_avvisi.borrow_mut() = regole;
    }

    /// Ciò che l'esito di un avviso deve sapere adesso: pannello, Non disturbare e se il sistema
    /// regge i suoni (in produzione solo Windows; nei test ovunque, col finto che conta).
    pub(crate) fn contesto_avviso(&self) -> ContestoAvviso {
        let pannello_aperto = self.pannello.borrow().upgrade().is_some();
        ContestoAvviso { pannello_aperto, non_disturbare: self.fonte_nd(), suoni_possibili: cfg!(any(windows, test)) }
    }

    /// L'esito di un fatto (D11): solo il suono, senza toast, dallo stesso `Suonatore` delle voci
    /// (H2-4). Suona se il fatto va in pillola, se la regola del suo tipo ha il suono (con «Suoni»
    /// acceso, pannello chiuso e il Non disturbare che lo lascia passare) e se il limite lo concede.
    pub(crate) fn avvisa_fatto(&self, tipo: TipoAvviso, ora: Instant) {
        let regole = self.regole_avvisi.borrow();
        let e = avvisi::esito(Some(tipo), tipo.livello(), &regole, &self.contesto_avviso());
        let in_pillola = avvisi::fatto_in_pillola(&regole, tipo.modulo());
        drop(regole);
        if in_pillola && e.suono && self.suonatore.borrow_mut().concedi(ora) {
            crate::sistema::suoni::suona();
        }
    }
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::arbitro::Mostra;
    use crate::attenzione::{self, Fonte, Livello, Voce, ID_BATTERIA, ID_CASA_TOKEN};
    use crate::avvisi::Dove;
    use crate::claude;
    use crate::pc_stats::{LetturaBatteria, StatoBatteria};
    use crate::ponte::test::{ponte_di_prova, ponte_di_prova_con};
    use casa_core::config::ConfigRegola;
    use casa_core::eventi::{CasaEvento, StatoConnessione};
    use claude_hook::evento::{EventoHook, TipoEvento};
    use std::time::Duration;

    const S: fn(u64) -> Duration = Duration::from_secs;

    /// Quanti toast sono partiti (finti: `notifiche::mostra_con_suono` nei test li conta e basta).
    fn toast() -> usize {
        crate::sistema::notifiche::CHIAMATE_PROVA.with(std::cell::Cell::get)
    }

    /// Ricalcola la pillola all'ora `ora` e dice che cosa mostra.
    fn mostra_a(p: &Ponte, ora: Instant) -> Mostra {
        p.aggiorna_umore_a(ora);
        p.mostrato.borrow().as_ref().map(|v| v.mostra.clone()).expect("la pillola ha una scelta")
    }

    /// La voce è nella Coda (cioè fra quelle che si mostrano).
    fn in_coda(p: &Ponte, id: &str) -> bool {
        p.attese.borrow().ordinate().iter().any(|v| v.id == id)
    }

    fn presente(p: &Ponte, id: &str) -> bool {
        p.attese.borrow().contiene(id)
    }

    /// Scrive la regola di un tipo nella configurazione e la rilegge (come farà il Task 5).
    fn regola(p: &Ponte, tipo: &str, r: ConfigRegola) {
        p.casa().aggiorna_config(|c| {
            c.avvisi.regole.insert(tipo.into(), r);
        });
        p.regole_avvisi_ricalcola();
    }

    fn dove(d: &str) -> ConfigRegola {
        ConfigRegola { dove: Some(d.into()), ..ConfigRegola::default() }
    }

    fn voce(id: &str, livello: Livello, fonte: Fonte, creata: Instant) -> Voce {
        Voce {
            id: id.into(),
            livello,
            fonte,
            titolo: format!("Titolo {id}"),
            dettaglio: String::new(),
            pulsanti: vec![],
            creata,
            permesso: None,
            destinazione: "coda",
            raggruppa_come: None,
        }
    }

    fn ev(sessione: &str, tipo: TipoEvento) -> EventoHook {
        EventoHook {
            sessione: sessione.into(),
            tipo,
            cartella: "progetto".into(),
            strumento: None,
            notifica: None,
            errore: None,
            riassunto: None,
        }
    }

    fn chiede(sessione: &str) -> EventoHook {
        EventoHook { strumento: Some("Bash".into()), riassunto: Some("ls -la".into()), ..ev(sessione, TipoEvento::PermissionRequest) }
    }

    fn aspetta(sessione: &str) -> String {
        claude::id_voci(sessione)[0].clone()
    }

    /// §3.4 nel ponte: con le regole di serie toast, Coda e pillola sono quelli di prima di H2.
    #[test]
    fn predefinite_come_oggi_nel_ponte() {
        let (_s, p, _pillola, _d) = ponte_di_prova();
        let t = Instant::now();
        let prima = toast();
        let permesso = claude::voce_permesso(1, &chiede("s1"), "", t, 0);
        let id_permesso = permesso.id.clone();
        p.metti_voce(permesso, true);
        p.metti_voce(voce(attenzione::ID_CASA_OFFLINE, Livello::Attenzione, Fonte::Casa, t), true);
        p.metti_voce(attenzione::voce_notifica("lavatrice", "Lavatrice", "Finita", t), true);
        let sistema = crate::sistema::scorciatoie::voce_non_attiva(crate::sistema::scorciatoie::Scorciatoia::Apri, true, t);
        assert!(sistema.id.starts_with(attenzione::PREFISSO_SISTEMA));
        let id_sistema = sistema.id.clone();
        p.metti_voce(sistema, true);
        assert_eq!(toast() - prima, 3, "permesso, attenzione e notifica di HA: come `toast()`");
        assert_eq!(mostra_a(&p, t + S(1)), Mostra::Bloccante { voce_id: id_permesso.clone(), altri: 0 });
        for id in [id_permesso.as_str(), attenzione::ID_CASA_OFFLINE, "casa.notifica.lavatrice", id_sistema.as_str()] {
            assert!(in_coda(&p, id), "{id}");
        }
        // Pannello aperto: un'altra attenzione entra senza toast.
        let pannello = crate::Pannello::new().unwrap();
        p.pannello_aperto(&pannello);
        p.riempi(&pannello);
        let t2 = t + S(2);
        p.metti_voce(voce("casa.garage", Livello::Attenzione, Fonte::Casa, t2), true);
        assert_eq!(toast() - prima, 3, "a pannello aperto niente toast");
        p.pannello_chiuso();
        // Tolto il permesso, l'attenzione non vista allarga la pillola per 20 s, poi il puntino.
        p.togli_voce(&id_permesso);
        assert_eq!(mostra_a(&p, t2 + Duration::from_millis(19_900)), Mostra::Attenzione { voce_id: "casa.garage".into() });
        assert_eq!(mostra_a(&p, t2 + S(20)), Mostra::Riposo { puntino: Some(Livello::Attenzione) });
    }

    /// H2-1: un file manomesso che mette il permesso su «Niente» e senza Focus non lo nasconde:
    /// pillola bloccante, voce in Coda, toast partito, con ogni Non disturbare.
    #[test]
    fn permesso_con_regola_manomessa_resta_in_pillola() {
        use crate::StatoPillolaUi;
        let config = r#"{"avvisi": {"suoni": true, "regole": {
            "permesso": {"dove": "niente", "focus": false},
            "casa-irraggiungibile": {"dove": "niente"}
        }}}"#;
        let (_s, p, pillola, _d) = ponte_di_prova_con(Some(config));
        // Il file è stato letto davvero: le altre due scelte hanno effetto.
        assert!(p.regole_avvisi.borrow().suoni);
        assert_eq!(p.regole_avvisi.borrow().regola(TipoAvviso::CasaIrraggiungibile).dove, Dove::Niente);
        let prima = toast();
        p.ricevi(CasaEvento::Stato(StatoConnessione::TokenNonValido));
        assert!(presente(&p, ID_CASA_TOKEN) && !in_coda(&p, ID_CASA_TOKEN), "«Niente» sulla casa nasconde");
        assert_eq!(toast(), prima, "e non fa il toast");
        // Non disturbare manuale acceso: il permesso vero passa lo stesso.
        p.non_disturbare_solo_focus(false);
        p.non_disturbare_manuale(true);
        p.non_disturbare(true);
        p.claude_permesso(7, chiede("s1"), None, 1, Instant::now());
        let id = claude::id_voce_permesso(7);
        assert_eq!(pillola.get_stato(), StatoPillolaUi::Bloccante);
        assert!(matches!(p.mostrato.borrow().as_ref().map(|v| &v.mostra), Some(Mostra::Bloccante { voce_id, .. }) if *voce_id == id));
        assert!(in_coda(&p, &id), "il permesso è nella Coda");
        assert_eq!(toast() - prima, 1, "il toast del permesso è partito");
        assert_eq!(p.attese.borrow().tipo(&id), Some(TipoAvviso::Permesso));
        p.togli_voce(&id);
        // Ogni «Dove» e ogni «focus» scritti per il permesso, con ogni Non disturbare.
        let t = Instant::now();
        let mut k = 100;
        for d in Dove::TUTTE {
            for focus in [false, true] {
                regola(&p, "permesso", ConfigRegola { dove: Some(d.id().into()), focus: Some(focus), suono: Some(true), ..ConfigRegola::default() });
                for nd in 0..3 {
                    p.non_disturbare_solo_focus(nd == 1);
                    p.non_disturbare_manuale(nd == 2);
                    p.non_disturbare(nd != 0);
                    k += 1;
                    let v = claude::voce_permesso(k, &chiede("s2"), "", t, 0);
                    let id = v.id.clone();
                    let prima = toast();
                    p.metti_voce(v, true);
                    let chi = format!("{d:?} focus={focus} nd={nd}");
                    assert_eq!(mostra_a(&p, t + S(30)), Mostra::Bloccante { voce_id: id.clone(), altri: 0 }, "{chi}");
                    assert!(in_coda(&p, &id), "{chi}");
                    assert_eq!(toast() - prima, 1, "{chi}");
                    p.togli_voce(&id);
                }
            }
        }
    }

    /// Review Focus 2: «Niente» su voci che una fonte rilegge come stato. La fonte continua come
    /// prima, nessun toast a ogni lettura; Coda, conteggi e puntino non le vedono.
    #[test]
    fn niente_nasconde_ma_tiene_lo_stato() {
        let config = r#"{"avvisi": {"regole": {
            "claude-collegamento-info": {"dove": "niente"},
            "pc-batteria-scarica": {"dove": "niente"},
            "casa-irraggiungibile": {"dove": "niente"}
        }}}"#;
        let (_s, p, _pillola, _d) = ponte_di_prova_con(Some(config));
        p.casa().aggiorna_config(|c| c.claude.collegato = true);
        let pannello = crate::Pannello::new().unwrap();
        p.pannello_aperto(&pannello);
        p.riempi(&pannello);
        p.pannello_chiuso();
        let prima = toast();
        let t = Instant::now();
        // «Claude Code da aggiornare».
        let aggiorna = Voce {
            titolo: claude::TITOLO_AGGIORNA.into(),
            destinazione: "agenti",
            ..voce(claude::ID_AGGIORNA, Livello::Informazione, Fonte::Claude, t)
        };
        p.metti_voce(aggiorna, true);
        assert!(presente(&p, claude::ID_AGGIORNA) && !in_coda(&p, claude::ID_AGGIORNA));
        assert_eq!(crate::coda::conteggi(&p.attese.borrow()), [0; 4], "non nei conteggi");
        assert_eq!(mostra_a(&p, t + S(1)), Mostra::Riposo { puntino: None }, "nessun puntino");
        p.pannello_aperto(&pannello);
        p.vista_claude(true);
        p.aggiorna_vista_claude();
        assert_eq!(pannello.get_elenco_stato().frase.as_str(), "Claude Code da aggiornare", "la pagina Agenti lo dice");
        p.vista_claude(false);
        p.pannello_chiuso();
        // La batteria al 9 % due volte di fila: la seconda lettura vede la voce (isteresi) e non
        // fa toast; la voce resta nascosta.
        let scarica = |percentuale| LetturaBatteria { percentuale, stato: StatoBatteria::Scarica };
        p.batteria(&scarica(9.0));
        assert!(presente(&p, ID_BATTERIA) && !in_coda(&p, ID_BATTERIA));
        assert_eq!(p.attese.borrow().voce(ID_BATTERIA).map(|v| v.livello), Some(Livello::Attenzione));
        p.batteria(&scarica(9.0));
        p.batteria(&scarica(11.0));
        assert_eq!(p.attese.borrow().voce(ID_BATTERIA).map(|v| v.livello), Some(Livello::Attenzione), "l'isteresi vede la voce nascosta");
        assert!(!in_coda(&p, ID_BATTERIA));
        // P18: sopra il 12 % scende a «Batteria bassa» (Solo Coda di serie): compare nella Coda,
        // senza toast.
        p.batteria(&scarica(15.0));
        assert_eq!(p.attese.borrow().voce(ID_BATTERIA).map(|v| v.livello), Some(Livello::Informazione));
        assert!(in_coda(&p, ID_BATTERIA));
        assert_eq!(p.attese.borrow().tipo(ID_BATTERIA), Some(TipoAvviso::BatteriaBassa));
        // La casa col token rifiutato, ricalcolata due volte: nessun toast.
        p.ricevi(CasaEvento::Stato(StatoConnessione::TokenNonValido));
        p.ricevi(CasaEvento::Stato(StatoConnessione::TokenNonValido));
        assert!(presente(&p, ID_CASA_TOKEN) && !in_coda(&p, ID_CASA_TOKEN));
        assert_eq!(toast(), prima, "nessun toast in tutto il test");
    }

    /// D3, P5: le cuffie su «Niente». La voce nascosta si toglie lo stesso quando le cuffie sono
    /// cariche (`ids_con_prefisso` la vede); il giorno dopo la voce nuova segue la regola di allora.
    #[test]
    fn niente_sulle_cuffie_si_toglie_lo_stesso() {
        use crate::sistema::batterie_bt::{id_voce, LetturaBt};
        let (_s, p, _pillola, _d) = ponte_di_prova_con(Some(r#"{"avvisi": {"regole": {"pc-cuffie": {"dove": "niente"}}}}"#));
        let lettura = |percentuale| LetturaBt { impronta: "0123456789abcdef".into(), nome: "Cuffie".into(), percentuale, connesso: true };
        let id = id_voce("0123456789abcdef");
        let t = Instant::now();
        p.bt_applica(&[lettura(12)], "2026-12-25", t);
        assert!(presente(&p, &id) && !in_coda(&p, &id), "nascosta");
        p.bt_applica(&[lettura(80)], "2026-12-25", t + S(900));
        assert!(!presente(&p, &id), "cariche: la voce nascosta si toglie");
        // Il giorno dopo, con la regola di serie (Solo Coda), la voce nuova si vede.
        regola(&p, "pc-cuffie", dove("coda"));
        p.bt_applica(&[lettura(12)], "2026-12-26", t + S(86_400));
        assert!(in_coda(&p, &id));
        // Spegnere l'avviso toglie anche le nascoste.
        regola(&p, "pc-cuffie", dove("niente"));
        p.togli_voce(&id);
        p.bt_applica(&[lettura(12)], "2026-12-27", t + S(2 * 86_400));
        assert!(presente(&p, &id) && !in_coda(&p, &id));
        p.togli_voci_bt(|_| true);
        assert!(!presente(&p, &id));
    }

    /// Review Focus 1: una regola cambiata vale dalla voce successiva. La voce già in attesa
    /// resta com'era (larga, visibile) anche quando si aggiorna, e non rifà il toast.
    #[test]
    fn regola_nuova_vale_dalla_voce_successiva() {
        let (_s, p, _pillola, _d) = ponte_di_prova();
        let (s1, s2) = (aspetta("s1"), aspetta("s2"));
        let t = Instant::now();
        let prima = toast();
        p.metti_voce(voce(&s1, Livello::Attenzione, Fonte::Claude, t), true);
        assert_eq!(toast() - prima, 1);
        assert_eq!(mostra_a(&p, t + S(1)), Mostra::Attenzione { voce_id: s1.clone() });
        regola(&p, "claude-aspetta", dove("niente"));
        let aggiornata = Voce { titolo: "Titolo nuovo".into(), ..voce(&s1, Livello::Attenzione, Fonte::Claude, t + S(2)) };
        p.metti_voce(aggiornata, true);
        assert_eq!(toast() - prima, 1, "un aggiornamento non rifà il toast");
        assert!(in_coda(&p, &s1), "resta visibile");
        assert_eq!(p.attese.borrow().voce(&s1).map(|v| v.titolo.clone()), Some("Titolo nuovo".into()));
        assert_eq!(mostra_a(&p, t + S(3)), Mostra::Attenzione { voce_id: s1.clone() }, "resta larga");
        p.metti_voce(voce(&s2, Livello::Attenzione, Fonte::Claude, t + S(4)), true);
        assert_eq!(toast() - prima, 1, "la voce nuova segue «Niente»: nessun toast");
        assert!(presente(&p, &s2) && !in_coda(&p, &s2));
    }

    /// Review Focus 3: col solo Focus «Claude ti aspetta» passa se la sua regola lo dice.
    #[test]
    fn aspetta_passa_nel_focus_solo_se_la_regola_lo_dice() {
        let (_s, p, _pillola, _d) = ponte_di_prova();
        p.non_disturbare_solo_focus(true);
        p.non_disturbare(true);
        assert_eq!(p.fonte_nd(), Some(crate::avvisi::FonteNd::Focus));
        let s1 = aspetta("s1");
        let t = Instant::now();
        p.metti_voce(voce(&s1, Livello::Attenzione, Fonte::Claude, t), true);
        assert_eq!(mostra_a(&p, t + S(1)), Mostra::Riposo { puntino: Some(Livello::Attenzione) }, "di serie non passa");
        regola(&p, "claude-aspetta", ConfigRegola { focus: Some(true), ..ConfigRegola::default() });
        assert_eq!(mostra_a(&p, t + S(2)), Mostra::Attenzione { voce_id: s1.clone() }, "con «anche durante il Focus» la pillola la mostra larga");
        assert_eq!(mostra_a(&p, t + S(20)), Mostra::Riposo { puntino: Some(Livello::Attenzione) });
    }

    /// Review Focus 3: col Focus più il Non disturbare manuale passa solo il bloccante.
    #[test]
    fn focus_e_manuale_insieme_passa_solo_il_bloccante() {
        let (_s, p, _pillola, _d) = ponte_di_prova();
        regola(&p, "claude-aspetta", ConfigRegola { focus: Some(true), ..ConfigRegola::default() });
        p.non_disturbare_solo_focus(false);
        p.non_disturbare_manuale(true);
        p.non_disturbare(true);
        assert_eq!(p.fonte_nd(), Some(crate::avvisi::FonteNd::Altro));
        let t = Instant::now();
        p.metti_voce(voce(&aspetta("s1"), Livello::Attenzione, Fonte::Claude, t), true);
        assert_eq!(mostra_a(&p, t + S(1)), Mostra::Riposo { puntino: Some(Livello::Attenzione) });
        let permesso = claude::voce_permesso(1, &chiede("s1"), "", t, 0);
        let id = permesso.id.clone();
        p.metti_voce(permesso, true);
        assert_eq!(mostra_a(&p, t + S(2)), Mostra::Bloccante { voce_id: id, altri: 0 });
        // Spento tutto, la fonte è nessuna.
        p.non_disturbare_manuale(false);
        p.non_disturbare(false);
        assert_eq!(p.fonte_nd(), None);
    }

    /// D11: «Claude ha finito» su «Solo Coda»: il fatto non va in pillola, la voce sta nella
    /// Coda; su «Niente» la voce non c'è nemmeno lì. Di serie la voce non allarga la pillola: la
    /// usa il fatto.
    #[test]
    fn claude_finito_fuori_dalla_pillola() {
        let fatto_id = |s: &str| claude::id_voci(s)[2].clone();
        let fine = |p: &Ponte, s: &str, n: u64| {
            p.claude_evento(ev(s, TipoEvento::UserPromptSubmit), n, Instant::now());
            p.claude_evento(ev(s, TipoEvento::Stop), n + 1, Instant::now());
        };
        // Di serie.
        let (_s, p, _pillola, _d) = ponte_di_prova();
        fine(&p, "s1", 1);
        let id = fatto_id("s1");
        assert!(in_coda(&p, &id), "la voce «Claude ha finito»");
        assert_eq!(p.attese.borrow().larga(&id), None, "la voce del fatto non si allarga");
        assert!(matches!(mostra_a(&p, Instant::now()), Mostra::Fatto { .. }), "di serie la pillola mostra il fatto");
        drop((_s, p, _pillola, _d));
        // Solo Coda.
        let (_s, p, _pillola, _d) = ponte_di_prova();
        regola(&p, "claude-finito", dove("coda"));
        fine(&p, "s1", 1);
        let id = fatto_id("s1");
        assert!(in_coda(&p, &id));
        assert!(!matches!(mostra_a(&p, Instant::now()), Mostra::Fatto { .. }), "il fatto non va in pillola");
        drop((_s, p, _pillola, _d));
        // Niente.
        let (_s, p, _pillola, _d) = ponte_di_prova();
        regola(&p, "claude-finito", dove("niente"));
        fine(&p, "s1", 1);
        let id = fatto_id("s1");
        assert!(presente(&p, &id) && !in_coda(&p, &id), "nemmeno nella Coda");
        assert!(!matches!(mostra_a(&p, Instant::now()), Mostra::Fatto { .. }));
    }

    /// §3.5: il tipo esplicito vince su quello che direbbe il prefisso dell'id.
    #[test]
    fn tipo_esplicito_vince_sul_prefisso() {
        let (_s, p, _pillola, _d) = ponte_di_prova();
        regola(&p, "aggiornamento-fallito", ConfigRegola { dove: Some("pillola".into()), secondi: Some(5), ..ConfigRegola::default() });
        let t = Instant::now();
        let v = voce(claude::ID_SPESA, Livello::Attenzione, Fonte::Claude, t);
        assert_eq!(crate::avvisi::tipo_di(&v), Some(TipoAvviso::ClaudeSpesa));
        let prima = toast();
        p.metti_voce_tipo(v, Some(TipoAvviso::AggiornamentoFallito), true);
        assert_eq!(p.attese.borrow().tipo(claude::ID_SPESA), Some(TipoAvviso::AggiornamentoFallito));
        // L'esito è quello di «Aggiornamento non riuscito» su «Solo pillola · 5 s», non quello
        // della spesa (Pillola e Windows · 20 s).
        assert_eq!(p.attese.borrow().larga(claude::ID_SPESA), Some(S(5)));
        assert_eq!(toast(), prima, "Solo pillola: niente toast");
        assert_eq!(mostra_a(&p, t + S(4)), Mostra::Attenzione { voce_id: claude::ID_SPESA.into() });
        assert_eq!(mostra_a(&p, t + S(5)), Mostra::Riposo { puntino: Some(Livello::Attenzione) });
    }

    // ─── I suoni (H2, Task 4) ────────────────────────────────────────────────

    /// Quanti toast sonori sono partiti (finti).
    fn toast_sonori() -> usize {
        crate::sistema::notifiche::SUONI_TOAST_PROVA.with(std::cell::Cell::get)
    }

    /// Quanti suoni senza toast sono partiti (finti).
    fn suoni_soli() -> usize {
        crate::sistema::suoni::SUONI_PROVA.with(std::cell::Cell::get)
    }

    /// Tutti i suoni: toast sonori più suoni senza toast.
    fn suoni() -> usize {
        toast_sonori() + suoni_soli()
    }

    fn errore(sessione: &str) -> String {
        claude::id_voci(sessione)[1].clone()
    }

    /// Una voce nuova di Claude (attenzione) all'ora `t`.
    fn metti_alle(p: &Ponte, id: &str, t: Instant) {
        p.metti_voce_tipo_alle(voce(id, Livello::Attenzione, Fonte::Claude, t), None, true, t);
    }

    const CON_SUONI: &str = r#"{"avvisi": {"suoni": true, "regole": {
        "claude-aspetta": {"suono": true},
        "claude-errore": {"dove": "pillola", "suono": true}
    }}}"#;

    /// D15: col toast suona il toast (muto di serie); senza toast suona `suoni::suona`.
    #[test]
    fn suono_col_toast_o_da_solo() {
        let (_s, p, _pillola, _d) = ponte_di_prova_con(Some(CON_SUONI));
        let t = Instant::now();
        let (t0, s0, x0) = (toast(), toast_sonori(), suoni_soli());
        metti_alle(&p, &aspetta("s1"), t);
        assert_eq!((toast() - t0, toast_sonori() - s0, suoni_soli() - x0), (1, 1, 0), "un toast col suono");
        metti_alle(&p, &errore("s2"), t + S(10));
        assert_eq!((toast() - t0, toast_sonori() - s0, suoni_soli() - x0), (1, 1, 1), "«Solo pillola»: il suono senza toast");
        // Un aggiornamento della stessa voce non suona di nuovo.
        metti_alle(&p, &errore("s2"), t + S(30));
        assert_eq!(suoni_soli() - x0, 1);
    }

    /// H2-4: dieci attenzioni diverse col suono nello stesso secondo: dieci toast, un suono in
    /// tutto. Lo stesso `Suonatore` vale anche per i suoni senza toast e per i fatti.
    #[test]
    fn dieci_voci_in_un_secondo_un_suono() {
        let (_s, p, _pillola, _d) = ponte_di_prova_con(Some(CON_SUONI));
        let t = Instant::now();
        let (t0, x0) = (toast(), suoni());
        for i in 0..10u64 {
            metti_alle(&p, &aspetta(&format!("s{i}")), t + Duration::from_millis(i * 100));
        }
        assert_eq!(toast() - t0, 10, "dieci toast");
        assert_eq!(suoni() - x0, 1, "un suono");
        // Nello stesso secondo, anche una voce «Solo pillola» e un fatto restano muti.
        metti_alle(&p, &errore("e1"), t + Duration::from_millis(1_000));
        regola(&p, "focus-finito", ConfigRegola { suono: Some(true), ..ConfigRegola::default() });
        p.avvisa_fatto(TipoAvviso::FocusFinito, t + Duration::from_millis(1_000));
        assert_eq!(suoni() - x0, 1, "sempre uno");
        // Dopo 10 s si suona di nuovo.
        metti_alle(&p, &errore("e2"), t + S(10));
        assert_eq!(suoni() - x0, 2);
    }

    /// Il suono vuole le due scelte: l'interruttore «Suoni» e il suono della regola. Senza, il
    /// toast parte muto.
    #[test]
    fn nessun_suono_senza_le_due_scelte() {
        // «Suoni» spento, regole col suono.
        let spento = r#"{"avvisi": {"suoni": false, "regole": {
            "claude-aspetta": {"suono": true},
            "claude-errore": {"dove": "pillola", "suono": true}
        }}}"#;
        let (_s, p, _pillola, _d) = ponte_di_prova_con(Some(spento));
        let t = Instant::now();
        let (t0, x0) = (toast(), suoni());
        metti_alle(&p, &aspetta("s1"), t);
        metti_alle(&p, &errore("s2"), t + S(20));
        assert_eq!((toast() - t0, suoni() - x0), (1, 0), "toast muto, nessun suono");
        drop((_s, p, _pillola, _d));
        // «Suoni» acceso, regole senza suono (di serie).
        let (_s, p, _pillola, _d) = ponte_di_prova_con(Some(r#"{"avvisi": {"suoni": true, "regole": {"claude-errore": {"dove": "pillola"}}}}"#));
        let (t0, x0) = (toast(), suoni());
        metti_alle(&p, &aspetta("s1"), t + S(40));
        metti_alle(&p, &errore("s2"), t + S(60));
        assert_eq!((toast() - t0, suoni() - x0), (1, 0), "toast muto, nessun suono");
    }

    /// D17 e §3.5: a pannello aperto nessun suono; col Non disturbare manuale suona solo il
    /// permesso (se la sua regola ha il suono); col Non disturbare del solo Focus suona ciò che ha
    /// «anche durante il Focus».
    #[test]
    fn nessun_suono_a_pannello_aperto_o_in_non_disturbare() {
        let config = r#"{"avvisi": {"suoni": true, "regole": {
            "permesso": {"suono": true},
            "claude-aspetta": {"suono": true, "focus": true},
            "claude-errore": {"dove": "pillola", "suono": true}
        }}}"#;
        let (_s, p, _pillola, _d) = ponte_di_prova_con(Some(config));
        let t = Instant::now();
        let x0 = suoni();
        // Pannello aperto.
        let pannello = crate::Pannello::new().unwrap();
        p.pannello_aperto(&pannello);
        p.riempi(&pannello);
        metti_alle(&p, &aspetta("s1"), t);
        metti_alle(&p, &errore("s2"), t + S(20));
        assert_eq!(suoni() - x0, 0, "a pannello aperto");
        p.pannello_chiuso();
        // Non disturbare manuale: un'attenzione no, un permesso col suono sì.
        p.non_disturbare_solo_focus(false);
        p.non_disturbare_manuale(true);
        p.non_disturbare(true);
        metti_alle(&p, &aspetta("s3"), t + S(40));
        metti_alle(&p, &errore("s4"), t + S(60));
        assert_eq!(suoni() - x0, 0, "Non disturbare manuale: niente per un'attenzione");
        let permesso = claude::voce_permesso(1, &chiede("s5"), "", t + S(80), 0);
        p.metti_voce_tipo_alle(permesso, None, true, t + S(80));
        assert_eq!(suoni() - x0, 1, "il permesso col suono passa");
        // Non disturbare del solo Focus: «Claude ti aspetta» con «anche durante il Focus» suona.
        p.non_disturbare_manuale(false);
        p.non_disturbare_solo_focus(true);
        p.non_disturbare(true);
        assert_eq!(p.fonte_nd(), Some(crate::avvisi::FonteNd::Focus));
        metti_alle(&p, &aspetta("s6"), t + S(100));
        assert_eq!(suoni() - x0, 2, "col solo Focus e «focus: true»");
        // Ma non «Errore di Claude», che non ha «anche durante il Focus».
        metti_alle(&p, &errore("s7"), t + S(120));
        assert_eq!(suoni() - x0, 2);
    }

    /// Una voce bloccante si annuncia sempre ai servizi (esce dalla ritirata), anche con un
    /// accanto nascosto: `metti_con` la forza visibile dopo, e l'annuncio non deve leggere
    /// l'accanto di prima (revisione del Task 3).
    #[test]
    fn bloccante_si_annuncia_anche_con_l_accanto_nascosto() {
        use crate::attenzione::Accanto;
        let nascosto = Accanto { tipo: Some(TipoAvviso::Permesso), larga: None, nascosta: true };
        assert!(crate::ponte::annuncia_arrivo(true, Livello::Bloccante, &nascosto));
        assert!(!crate::ponte::annuncia_arrivo(true, Livello::Attenzione, &nascosto));
        assert!(!crate::ponte::annuncia_arrivo(false, Livello::Bloccante, &nascosto));
        let visibile = Accanto { nascosta: false, ..nascosto };
        assert!(crate::ponte::annuncia_arrivo(true, Livello::Informazione, &visibile));
    }
}
