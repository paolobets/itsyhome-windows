//! Le regole degli avvisi nel ponte (H2, Task 3): le regole stanno in memoria (D14) e si
//! ricalcolano dalla configurazione all'avvio e a ogni modifica (Task 5). Il ponte le usa in
//! `metti_voce_tipo` (che cosa fa una voce nuova) e in `scegli_pillola` (fatti e tipi ammessi).
//! Il suono dei fatti (Task 4) passa da `avvisa_fatto`, con lo stesso `Suonatore` delle voci.
//! Impostazioni › Avvisi (Task 5): `collega_avvisi` collega la sezione, `riempi_avvisi` scrive le
//! righe, `cambia_avviso` controlla, salva e fa valere subito una scelta.
//! «Prova» (Task 6, D19): `prova_tipo` arma la sveglia singola dei 2 s, `prova_scatta_alle` mette
//! la voce di prova come una voce vera del suo tipo (e il fatto finto per i tipi che sono fatti).

use super::{aggiorna_modello, Ponte};
use crate::arbitro::Fatto;
use crate::attenzione;
use crate::avvisi::{self, ContestoAvviso, Dove, DurataLarga, Regola, Regole, RigaAvviso, Testo, TipoAvviso};
use crate::moduli::modulo::attivo;
use crate::moduli::FOCUS;
use crate::{FinestraImpostazioni, RigaAvvisoUi};
use slint::{ModelRc, SharedString, VecModel};
use std::time::{Duration, Instant};

/// La nota della riga del permesso (D12).
pub(crate) const NOTA_PERMESSO: &str = "I permessi si vedono sempre: è una regola di sicurezza.";

/// Dopo quanto arriva la «Prova» (D19).
pub(crate) const PROVA_DOPO: Duration = Duration::from_secs(2);
/// Per quanto resta il fatto finto della «Prova» di «Claude ha finito» e di «Focus finito» (D19).
pub(crate) const FATTO_DI_PROVA_PER: Duration = Duration::from_secs(30);
/// Il resto del fatto di prova, accanto al suo nome nella pillola.
const RESTO_FATTO_DI_PROVA: &str = "avviso di prova";
/// Per quanto resta la prova di un tipo bloccante (il Permesso), se Paolo non l'archivia prima
/// (giro 1 del Task 6, H2-1).
pub(crate) const PROVA_BLOCCANTE_PER: Duration = Duration::from_secs(30);

/// L'id della voce di prova di un tipo: `prova.<id del tipo>`.
fn id_di_prova(t: TipoAvviso) -> String {
    format!("{}{}", attenzione::PREFISSO_PROVA, t.id())
}

/// Il sistema regge i suoni e ha le sorgenti solo Windows (P7): in produzione solo Windows; nei
/// test ovunque, perché le prove valgano uguali su ogni sistema della CI.
const WINDOWS: bool = cfg!(any(windows, test));

thread_local! {
    /// Le parole di «Dove», un modello per ogni elenco di scelte (5, 2 o 1 voci), creato una volta
    /// sola: `ModelRc` si confronta per identità, e un modello nuovo a ogni riga riscriverebbe
    /// tutte le righe a ogni `riempi_avvisi`.
    static SCELTE_DOVE: Vec<(&'static [Dove], ModelRc<SharedString>)> = [
        avvisi::scelte_dove(TipoAvviso::ClaudeAspetta),
        avvisi::scelte_dove(TipoAvviso::FocusFinito),
        avvisi::scelte_dove(TipoAvviso::Permesso),
    ]
    .into_iter()
    .map(|s| {
        let parole: Vec<SharedString> = s.iter().map(|d| d.parola().into()).collect();
        (s, ModelRc::new(VecModel::from(parole)))
    })
    .collect();
}

fn parole_dove(scelte: &'static [Dove]) -> ModelRc<SharedString> {
    SCELTE_DOVE.with(|m| m.iter().find(|(s, _)| *s == scelte).map(|(_, modello)| modello.clone()).unwrap_or_default())
}

/// La riga per la finestra: la regola del tipo nelle posizioni dei selettori e i nomi per Narrator.
pub(crate) fn riga_ui(r: &RigaAvviso, regola: &Regola) -> RigaAvvisoUi {
    let t = r.tipo;
    let scelte = avvisi::scelte_dove(t);
    let posizione = |i: Option<usize>| i.map_or(0, |i| i as i32);
    RigaAvvisoUi {
        id: t.id().into(),
        intestazione: r.intestazione.unwrap_or("").into(),
        nome: t.nome().into(),
        riassunto: r.riassunto.as_str().into(),
        aperta: r.aperta,
        scelte_dove: parole_dove(scelte),
        dove: posizione(scelte.iter().position(|d| *d == regola.dove)),
        dove_fisso: t == TipoAvviso::Permesso,
        nota: if t == TipoAvviso::Permesso { NOTA_PERMESSO } else { "" }.into(),
        con_durata: r.con_durata,
        durata: posizione(DurataLarga::TUTTE.iter().position(|d| *d == regola.per)),
        con_suono: r.con_suono,
        suono: regola.suono,
        con_focus: r.con_focus,
        focus: regola.focus,
        con_testo: r.con_testo,
        testo: if regola.testo == Testo::Fonte { 1 } else { 0 },
        nome_apri: format!("{} le regole di {}", if r.aperta { "Chiudi" } else { "Apri" }, t.nome()).into(),
        nome_prova: format!("Prova: {}", t.nome()).into(),
    }
}

/// Le righe per la finestra dalle regole (`avvisi::righe`, poi `riga_ui`).
pub(crate) fn righe_ui(regole: &Regole, presente: impl Fn(TipoAvviso) -> bool, aperta: Option<TipoAvviso>, windows: bool) -> Vec<RigaAvvisoUi> {
    avvisi::righe(regole, presente, aperta, windows).iter().map(|r| riga_ui(r, &regole.regola(r.tipo))).collect()
}

impl Ponte {
    /// Rilegge le regole dalla configurazione (`config.avvisi`) e le tiene in `regole_avvisi`.
    /// Valgono dalla voce successiva: le voci già in attesa tengono il loro accanto (D2).
    pub(crate) fn regole_avvisi_ricalcola(&self) {
        let regole = self.casa.con_config(|c| Regole::da_config(&c.avvisi));
        *self.regole_avvisi.borrow_mut() = regole;
    }

    /// Impostazioni › Avvisi (Task 5): le righe, gli interruttori generali e i comandi.
    pub(crate) fn collega_avvisi(&self, f: &FinestraImpostazioni) {
        f.set_suoni_disponibili(WINDOWS);
        f.set_righe_avvisi(ModelRc::from(self.righe_avvisi.clone()));
        self.riempi_avvisi(f);
        f.on_cambia_avvisi_windows(|si| {
            if let Some(p) = super::ponte() {
                p.cambia_avvisi_generali(|c| c.notifiche_windows = si);
            }
        });
        f.on_cambia_avvisi_suoni(|si| {
            if let Some(p) = super::ponte() {
                p.cambia_avvisi_generali(|c| c.suoni = si);
            }
        });
        f.on_apri_avviso(|id| {
            if let Some(p) = super::ponte() {
                p.apri_avviso(&id);
            }
        });
        f.on_cambia_avviso(|tipo, campo, indice| {
            if let Some(p) = super::ponte() {
                p.cambia_avviso(&tipo, &campo, indice);
            }
        });
        f.on_prova_avviso(|id| {
            if let Some(p) = super::ponte() {
                p.prova_dalla_finestra(&id);
            }
        });
    }

    /// Solo nei test: la finestra delle Impostazioni collegata come fa `collega_finestra` per la
    /// sezione Avvisi (senza registro dell'avvio né Claude).
    #[cfg(test)]
    pub(crate) fn collega_avvisi_di_prova(&self, f: &FinestraImpostazioni) {
        use slint::ComponentHandle;
        *self.finestra.borrow_mut() = f.as_weak();
        self.collega_avvisi(f);
    }

    /// Il modulo di un tipo c'è: Agenti, Casa, PC e Sistema sempre; Focus, Agenda e Mail solo se accesi.
    fn modulo_degli_avvisi_presente(&self, t: TipoAvviso) -> bool {
        match t.modulo() {
            "focus" => {
                let nel_registro = self.registro.borrow().moduli().iter().any(|m| m.id == FOCUS.id);
                nel_registro && self.casa.con_config(|c| attivo(&c.moduli, FOCUS.id))
            }
            // L'account Google (H3) c'è solo su Windows, da quando Paolo ha scelto il file del client:
            // altrove una configurazione portata da un altro PC non basta.
            "google" => cfg!(windows) && self.casa.con_config(|c| !c.google.client_id.is_empty()),
            // L'aggiornamento di isola (H4, D16) c'è solo su Windows, nelle prove comprese.
            "isola" => cfg!(windows),
            // Moduli solo di Windows: altrove il registro non li ha.
            id @ ("agenda" | "mail" | "disco") => {
                let nel_registro = self.registro.borrow().moduli().iter().any(|m| m.id == id);
                nel_registro && self.casa.con_config(|c| attivo(&c.moduli, id))
            }
            _ => true,
        }
    }

    /// Scrive righe e interruttori generali nella finestra (solo ciò che è cambiato). Una riga
    /// aperta che non c'è più (il Focus spento) si dimentica, così Esc chiude la finestra.
    pub(crate) fn riempi_avvisi(&self, f: &FinestraImpostazioni) {
        let regole = self.regole_avvisi.borrow().clone();
        let presenti: Vec<TipoAvviso> = avvisi::TUTTI.iter().copied().filter(|t| self.modulo_degli_avvisi_presente(*t)).collect();
        let mut aperta = self.avviso_aperto.get();
        let righe = righe_ui(&regole, |t| presenti.contains(&t), aperta, WINDOWS);
        if aperta.is_some_and(|t| !righe.iter().any(|r| r.id.as_str() == t.id())) {
            aperta = None;
            self.avviso_aperto.set(None);
        }
        aggiorna_modello(&self.righe_avvisi, righe);
        let id_aperto = aperta.map_or("", |t| t.id());
        if f.get_avviso_aperto().as_str() != id_aperto {
            f.set_avviso_aperto(id_aperto.into());
        }
        if f.get_avvisi_windows() != regole.notifiche_windows {
            f.set_avvisi_windows(regole.notifiche_windows);
        }
        if f.get_avvisi_suoni() != regole.suoni {
            f.set_avvisi_suoni(regole.suoni);
        }
    }

    /// La sezione Avvisi della finestra delle Impostazioni aperta, se c'è.
    pub(crate) fn riempi_avvisi_aperta(&self) {
        if let Some(f) = self.finestra.borrow().upgrade() {
            self.riempi_avvisi(&f);
        }
    }

    /// Il «›» di una riga: apre quella (e chiude l'altra); `""`, o un id che non è un tipo, chiude.
    pub(crate) fn apri_avviso(&self, id: &str) {
        self.avviso_aperto.set(TipoAvviso::da_id(id));
        self.riempi_avvisi_aperta();
    }

    /// Un interruttore generale («Notifiche di Windows», «Suoni»): salvato e subito in uso.
    fn cambia_avvisi_generali(&self, f: impl FnOnce(&mut casa_core::config::ConfigAvvisi)) {
        self.casa.aggiorna_config(|c| f(&mut c.avvisi));
        self.regole_avvisi_ricalcola();
        self.aggiorna_umore();
        self.riempi_avvisi_aperta();
    }

    /// Una scelta di una riga (H2-3): tipo (`da_id`), campo (`CAMPI`) e indice (fra le scelte che
    /// la riga offre) si controllano; se qualcosa non va si ignora e le righe si riscrivono come
    /// sono. Altrimenti la regola intera di quel tipo si salva (`scrivi_in`: il resto della
    /// configurazione, anche ciò che questa versione non conosce, resta), le regole si rileggono e
    /// la pillola si ricalcola subito: un fatto escluso dalla regola nuova sparisce.
    pub(crate) fn cambia_avviso(&self, tipo: &str, campo: &str, indice: i32) {
        let nuove = TipoAvviso::da_id(tipo).and_then(|t| {
            let mut r = self.regole_avvisi.borrow().clone();
            r.cambia(t, campo, indice, WINDOWS).then_some((t, r))
        });
        if let Some((t, r)) = nuove {
            self.casa.aggiorna_config(|c| r.scrivi_in(t, &mut c.avvisi));
            self.regole_avvisi_ricalcola();
            self.aggiorna_umore();
        }
        self.riempi_avvisi_aperta();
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

    /// «Prova» di una riga (H2-3): vale solo per un tipo che ha una riga adesso (disponibile, col
    /// modulo presente, e sul sistema giusto); qualunque altro id dalla finestra si ignora.
    pub(crate) fn prova_dalla_finestra(&self, id: &str) {
        let Some(t) = TipoAvviso::da_id(id) else { return };
        let ha_riga = {
            let regole = self.regole_avvisi.borrow();
            avvisi::righe(&regole, |x| self.modulo_degli_avvisi_presente(x), None, WINDOWS).iter().any(|r| r.tipo == t)
        };
        if ha_riga {
            self.prova_tipo(t);
        }
    }

    /// La «Prova» di un tipo (D19): una sveglia singola di 2 s, che sostituisce quella di una prova
    /// precedente non ancora arrivata; allo scadere `prova_scatta_alle`.
    pub(crate) fn prova_tipo(&self, t: TipoAvviso) {
        self.prova_in_arrivo.set(Some(t));
        self.sveglia_prova.start(slint::TimerMode::SingleShot, PROVA_DOPO, || {
            if let Some(p) = super::ponte() {
                p.prova_scatta_alle(Instant::now());
            }
        });
    }

    /// La prova in arrivo scatta all'ora `ora` (P6: l'ora la dà il chiamante, la sveglia o i test).
    /// La voce `prova.<id>` ancora in attesa si toglie prima, così la nuova è una novità con
    /// pillola, toast e suono; poi entra come una voce vera del suo tipo (`metti_voce_tipo_alle`).
    /// I due tipi che sono fatti hanno anche il fatto finto per 30 s; «Focus finito» ha **solo**
    /// quello, e il suo suono passa da `avvisa_fatto` (P19: per «Claude ha finito» suona la voce).
    pub(crate) fn prova_scatta_alle(&self, ora: Instant) {
        self.sveglia_prova.stop();
        let Some(t) = self.prova_in_arrivo.take() else { return };
        let v = attenzione::voce_di_prova_tipo(t, ora);
        self.togli_voce(&v.id);
        if t.e_fatto() {
            let fatto = Fatto { modulo: t.modulo(), id: v.id.clone(), nome: v.titolo.clone(), resto: RESTO_FATTO_DI_PROVA.into(), durata: None, finito: ora, visto_alle: None };
            *self.fatto_di_prova.borrow_mut() = Some((fatto, ora + FATTO_DI_PROVA_PER));
            self.sveglia_fatto_di_prova.start(slint::TimerMode::SingleShot, FATTO_DI_PROVA_PER, || {
                if let Some(p) = super::ponte() {
                    p.fatto_di_prova.borrow_mut().take();
                    p.aggiorna_umore();
                }
            });
        }
        if t == TipoAvviso::FocusFinito {
            self.avvisa_fatto(t, ora);
            self.aggiorna_umore_a(ora);
        } else {
            self.metti_voce_tipo_alle(v, Some(t), true, ora);
        }
        // Giro 1 (H2-1): la prova di un tipo bloccante non resta oltre i 30 s.
        if t.livello() == attenzione::Livello::Bloccante {
            self.prova_bloccante.set(Some((t, ora + PROVA_BLOCCANTE_PER)));
            self.sveglia_prova_bloccante.start(slint::TimerMode::SingleShot, PROVA_BLOCCANTE_PER + super::MARGINE_SVEGLIA, || {
                if let Some(p) = super::ponte() {
                    p.prova_bloccante_scade_alle(Instant::now());
                }
            });
        }
    }

    /// La prova di un tipo bloccante (il Permesso) scade a `ora` (P6: l'ora la dà il chiamante, la
    /// sua sveglia singola o i test): da 30 s dopo lo scatto si toglie, e con lei la sospensione di
    /// guardiano e schermo intero (giro 1 del Task 6, H2-1).
    pub(crate) fn prova_bloccante_scade_alle(&self, ora: Instant) {
        let Some((t, fine)) = self.prova_bloccante.get() else { return };
        if ora < fine {
            return;
        }
        self.prova_bloccante.set(None);
        self.sveglia_prova_bloccante.stop();
        self.togli_voce(&id_di_prova(t));
    }

    /// Un permesso vero arriva (giro 1 del Task 6, H2-1): le prove dei tipi bloccanti se ne vanno.
    /// Solo dalle attese: chi chiama (`metti_voce_tipo_alle`) le ricalcola subito dopo.
    pub(crate) fn togli_prove_bloccanti(&self) {
        self.prova_bloccante.set(None);
        self.sveglia_prova_bloccante.stop();
        let mut attese = self.attese.borrow_mut();
        for t in avvisi::TUTTI.into_iter().filter(|t| t.livello() == attenzione::Livello::Bloccante) {
            attese.togli(&id_di_prova(t));
        }
    }

    /// Il fatto di prova, se c'è ancora a `ora` (la sua fine è 30 s dopo lo scatto): lo aggiunge ai
    /// fatti `attivita_e_fatti`, prima dei visti, così sfuma come gli altri (P19).
    pub(crate) fn fatto_di_prova_alle(&self, ora: Instant) -> Option<Fatto> {
        self.fatto_di_prova.borrow().as_ref().filter(|(_, fine)| ora < *fine).map(|(f, _)| f.clone())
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

    // ─── Impostazioni › Avvisi (H2, Task 5) ──────────────────────────────────

    /// La finestra delle Impostazioni collegata come fa `collega_finestra` per la sezione Avvisi.
    fn finestra(p: &Ponte) -> FinestraImpostazioni {
        use slint::ComponentHandle;
        let f = FinestraImpostazioni::new().expect("impostazioni");
        *p.finestra.borrow_mut() = f.as_weak();
        p.collega_avvisi(&f);
        f
    }

    fn righe_di(f: &FinestraImpostazioni) -> Vec<RigaAvvisoUi> {
        use slint::Model;
        f.get_righe_avvisi().iter().collect()
    }

    fn riga_di(f: &FinestraImpostazioni, id: &str) -> Option<RigaAvvisoUi> {
        righe_di(f).into_iter().find(|r| r.id.as_str() == id)
    }

    fn indice_di(t: TipoAvviso, d: Dove) -> i32 {
        avvisi::scelte_dove(t).iter().position(|x| *x == d).expect("una scelta del tipo") as i32
    }

    /// Una scelta dalla finestra si salva (la regola intera del tipo), vale subito nelle regole
    /// del ponte e nella riga, e la voce successiva la segue: «Solo Windows» fa il toast e non
    /// allarga la pillola.
    #[test]
    fn cambia_avviso_salva_e_vale_subito() {
        let (_s, p, _pillola, _d) = ponte_di_prova();
        let f = finestra(&p);
        assert_eq!(riga_di(&f, "claude-aspetta").map(|r| r.riassunto.to_string()).as_deref(), Some("Pillola e Windows · 20 s"));
        p.cambia_avviso("claude-aspetta", "dove", indice_di(TipoAvviso::ClaudeAspetta, Dove::Windows));
        let salvata = p.casa().con_config(|c| c.avvisi.regole.get("claude-aspetta").cloned()).expect("la regola salvata");
        assert_eq!(salvata.dove.as_deref(), Some("windows"));
        assert_eq!((salvata.secondi, salvata.suono, salvata.focus, salvata.testo.as_deref()), (Some(20), Some(false), Some(false), Some("completo")), "la regola intera");
        assert_eq!(p.regole_avvisi.borrow().regola(TipoAvviso::ClaudeAspetta).dove, Dove::Windows);
        let riga = riga_di(&f, "claude-aspetta").expect("la riga");
        assert_eq!((riga.riassunto.as_str(), riga.dove, riga.con_durata), ("Solo Windows", 2, false));
        // La voce successiva: il toast sì, la pillola larga no.
        let t = Instant::now();
        let id = aspetta("s1");
        let prima = toast();
        p.metti_voce(voce(&id, Livello::Attenzione, Fonte::Claude, t), true);
        assert_eq!(toast() - prima, 1, "Solo Windows: il toast");
        assert_eq!(p.attese.borrow().larga(&id), None);
        assert_eq!(mostra_a(&p, t + S(1)), Mostra::Riposo { puntino: Some(Livello::Attenzione) }, "la pillola non si allarga");
        // Un interruttore: 1 acceso, 0 spento.
        p.cambia_avviso("claude-errore", "suono", 1);
        assert!(p.regole_avvisi.borrow().regola(TipoAvviso::ClaudeErrore).suono);
        assert!(riga_di(&f, "claude-errore").is_some_and(|r| r.suono));
        p.cambia_avviso("claude-errore", "suono", 0);
        assert!(!p.regole_avvisi.borrow().regola(TipoAvviso::ClaudeErrore).suono);
    }

    /// H2-3: dalla finestra arrivano un tipo sconosciuto, un campo che non c'è, un indice fuori
    /// elenco o «Dove» del permesso: configurazione e regole restano identiche e le righe si
    /// riscrivono come sono.
    #[test]
    fn valori_fuori_elenco_dalla_ui_ignorati() {
        let config = r#"{"avvisi": {"regole": {"claude-errore": {"dove": "coda", "futuro": 1}}}}"#;
        let (_s, p, _pillola, _d) = ponte_di_prova_con(Some(config));
        let f = finestra(&p);
        let config_prima = p.casa().config();
        let regole_prima = p.regole_avvisi.borrow().clone();
        let righe_prima = righe_di(&f);
        assert_eq!(riga_di(&f, "claude-errore").map(|r| r.riassunto.to_string()).as_deref(), Some("Solo Coda"));
        let rifiutate: [(&str, &str, i32); 14] = [
            ("boh", "dove", 0),
            ("", "dove", 0),
            ("CLAUDE-ASPETTA", "dove", 0),
            ("claude-aspetta", "colore", 0),
            ("claude-aspetta", "", 0),
            ("claude-aspetta", "dove", 9),
            ("claude-aspetta", "dove", -1),
            ("claude-aspetta", "durata", 9),
            ("claude-aspetta", "durata", -1),
            ("claude-aspetta", "testo", 2),
            ("permesso", "dove", 0),
            ("permesso", "dove", 4),
            ("permesso", "focus", 0),
            ("documenti-revisione", "dove", 0),
        ];
        for (tipo, campo, indice) in rifiutate {
            p.cambia_avviso(tipo, campo, indice);
            let chi = format!("{tipo:?} {campo:?} {indice}");
            assert!(p.casa().config() == config_prima, "configurazione identica: {chi}");
            assert_eq!(*p.regole_avvisi.borrow(), regole_prima, "{chi}");
            assert_eq!(righe_di(&f), righe_prima, "{chi}");
        }
    }

    /// Review Focus 5: una configurazione di una versione più nuova, con un tipo che questa non
    /// conosce: una modifica a «Errore di Claude» lo lascia com'è, in memoria e sul disco.
    #[test]
    fn tipo_futuro_conservato_dopo_una_modifica() {
        let config = r#"{"avvisi": {"regole": {
            "tipo-del-2030": {"dove": "ologramma", "colore": "blu"},
            "claude-errore": {"dove": "coda", "futuro": 1}
        }}}"#;
        let (s, p, pillola, d) = ponte_di_prova_con(Some(config));
        let futuro_prima = p.casa().con_config(|c| c.avvisi.regole.get("tipo-del-2030").cloned()).expect("letto");
        p.cambia_avviso("claude-errore", "testo", 1);
        let (futuro, errore) = p.casa().con_config(|c| (c.avvisi.regole.get("tipo-del-2030").cloned(), c.avvisi.regole.get("claude-errore").cloned()));
        assert_eq!(futuro, Some(futuro_prima), "il tipo di domani resta");
        let errore = errore.expect("la regola cambiata");
        assert_eq!((errore.dove.as_deref(), errore.testo.as_deref()), (Some("coda"), Some("fonte")));
        assert_eq!(errore.extra.get("futuro"), Some(&serde_json::json!(1)), "il campo che non conosco resta");
        // Sul disco: il servizio salva sul suo thread, e chiuderlo aspetta i salvataggi in coda.
        drop((s, p, pillola));
        let su_disco: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(d.path().join("assistente.json")).expect("sul disco")).expect("json");
        let regole = &su_disco["avvisi"]["regole"];
        assert_eq!(regole["tipo-del-2030"], serde_json::json!({ "dove": "ologramma", "colore": "blu" }));
        assert_eq!(regole["claude-errore"]["testo"], "fonte");
        assert_eq!(regole["claude-errore"]["futuro"], 1);
    }

    /// Una regola cambiata vale subito per la pillola (nota del Task 3): il fatto di «Claude ha
    /// finito» in pillola sparisce appena la sua regola passa a «Solo Coda», senza aspettare un
    /// altro ricalcolo.
    #[test]
    fn regola_cambiata_ricalcola_subito_la_pillola() {
        let (_s, p, _pillola, _d) = ponte_di_prova();
        p.claude_evento(ev("s1", TipoEvento::UserPromptSubmit), 1, Instant::now());
        p.claude_evento(ev("s1", TipoEvento::Stop), 2, Instant::now());
        let mostrato = |p: &Ponte| p.mostrato.borrow().as_ref().map(|v| v.mostra.clone());
        assert!(matches!(mostrato(&p), Some(Mostra::Fatto { .. })), "di serie il fatto è in pillola");
        p.cambia_avviso("claude-finito", "dove", indice_di(TipoAvviso::ClaudeFinito, Dove::Coda));
        assert!(!matches!(mostrato(&p), Some(Mostra::Fatto { .. })), "sparito subito: {:?}", mostrato(&p));
    }

    /// Una riga sola aperta; il modulo spento (il Focus) toglie le sue righe, anche quella aperta,
    /// e riacceso le rimette (`scrivi_interruttori`).
    #[test]
    fn riga_aperta_e_modulo_spento() {
        let (_s, p, _pillola, _d) = ponte_di_prova();
        let f = finestra(&p);
        assert!(riga_di(&f, "focus-finito").is_some(), "il Focus acceso ha la sua riga");
        assert_eq!(f.get_avviso_aperto().as_str(), "");
        p.apri_avviso("claude-aspetta");
        p.apri_avviso("focus-finito");
        let aperte: Vec<String> = righe_di(&f).iter().filter(|r| r.aperta).map(|r| r.id.to_string()).collect();
        assert_eq!(aperte, ["focus-finito"], "una sola alla volta");
        assert_eq!(f.get_avviso_aperto().as_str(), "focus-finito");
        assert_eq!(riga_di(&f, "focus-finito").map(|r| r.nome_apri.to_string()).as_deref(), Some("Chiudi le regole di Focus finito"));
        p.cambia_modulo_attivo("focus", false);
        assert!(riga_di(&f, "focus-finito").is_none(), "spento, la riga non c'è");
        assert_eq!(f.get_avviso_aperto().as_str(), "", "e la riga aperta si dimentica");
        p.cambia_modulo_attivo("focus", true);
        assert!(riga_di(&f, "focus-finito").is_some_and(|r| !r.aperta));
        p.apri_avviso("claude-aspetta");
        p.apri_avviso("");
        assert!(righe_di(&f).iter().all(|r| !r.aperta));
        // La finestra chiusa dimentica la riga aperta.
        p.apri_avviso("permesso");
        p.finestra_chiusa();
        assert_eq!(p.avviso_aperto.get(), None);
    }

    /// Gli interruttori generali si salvano e valgono subito.
    #[test]
    fn interruttori_generali_salvati() {
        let (_s, p, _pillola, _d) = ponte_di_prova();
        let f = finestra(&p);
        assert!(f.get_avvisi_windows() && !f.get_avvisi_suoni());
        assert_eq!(f.get_suoni_disponibili(), WINDOWS);
        p.cambia_avvisi_generali(|c| c.notifiche_windows = false);
        assert!(!p.casa().con_config(|c| c.avvisi.notifiche_windows));
        assert!(!p.regole_avvisi.borrow().notifiche_windows);
        assert!(!f.get_avvisi_windows());
        let prima = toast();
        p.metti_voce(voce(&aspetta("s1"), Livello::Attenzione, Fonte::Claude, Instant::now()), true);
        assert_eq!(toast(), prima, "«Notifiche di Windows» spento: nessun toast");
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

    // ─── «Prova» per ogni tipo (H2, Task 6) ──────────────────────────────────

    /// Fa passare `ms` millisecondi sull'orologio finto di Slint e fa scattare le sveglie scadute.
    fn avanza(ms: u64) {
        slint::platform::update_timers_and_animations();
        i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(ms));
        slint::platform::update_timers_and_animations();
    }

    /// Le voci di prova in attesa (nascoste comprese).
    fn voci_di_prova(p: &Ponte) -> Vec<String> {
        p.attese.borrow().ids_con_prefisso(attenzione::PREFISSO_PROVA)
    }

    /// D19: la prova arriva dopo 2 s (la sveglia vera, sull'orologio finto di Slint) con l'esito di
    /// una voce vera: di serie «Claude ti aspetta» allarga la pillola e fa un toast; con «Solo
    /// Windows» il toast sì, la pillola no. Una seconda prova prima dei 2 s sostituisce la prima.
    #[test]
    fn prova_arriva_dopo_due_secondi_col_suo_esito() {
        let (_s, p, _pillola, _d) = ponte_di_prova();
        let id = "prova.claude-aspetta";
        let prima = toast();
        p.prova_tipo(TipoAvviso::ClaudeAspetta);
        avanza(1_900);
        assert!(!presente(&p, id), "a 1,9 s niente");
        assert_eq!(toast(), prima);
        avanza(100);
        assert!(in_coda(&p, id), "a 2 s la voce");
        assert_eq!(p.attese.borrow().tipo(id), Some(TipoAvviso::ClaudeAspetta));
        assert_eq!(toast() - prima, 1, "un toast");
        assert_eq!(mostra_a(&p, Instant::now()), Mostra::Attenzione { voce_id: id.into() }, "la pillola larga");
        // «Solo Windows»: il toast sì, la pillola non si allarga.
        regola(&p, "claude-aspetta", dove("windows"));
        let t = Instant::now();
        p.prova_tipo(TipoAvviso::ClaudeAspetta);
        p.prova_scatta_alle(t);
        assert_eq!(toast() - prima, 2, "Solo Windows: il toast");
        assert!(in_coda(&p, id));
        assert_eq!(mostra_a(&p, t + S(1)), Mostra::Riposo { puntino: Some(Livello::Attenzione) }, "la pillola non si allarga");
        // Una seconda prova prima dei 2 s sostituisce la prima: arriva solo la seconda, 2 s dopo.
        p.togli_voce(id);
        p.prova_tipo(TipoAvviso::ClaudeAspetta);
        avanza(1_000);
        p.prova_tipo(TipoAvviso::CasaIrraggiungibile);
        avanza(1_000);
        assert!(voci_di_prova(&p).is_empty(), "la sveglia è ripartita dalla seconda prova");
        avanza(1_000);
        assert_eq!(voci_di_prova(&p), ["prova.casa-irraggiungibile"], "una voce sola");
        assert!(!p.sveglia_prova.running(), "nessuna sveglia resta accesa");
    }

    /// D19: due prove di fila, di tipi diversi, allargano entrambe (il limite per modulo non vale per
    /// le prove, che hanno tutte il modulo «prova»); la stessa prova ripetuta con la prima ancora in
    /// attesa toglie quella vecchia, e la nuova fa di nuovo toast e pillola.
    #[test]
    fn due_prove_di_fila() {
        let (_s, p, _pillola, _d) = ponte_di_prova();
        let t = Instant::now();
        let prima = toast();
        p.prova_tipo(TipoAvviso::ClaudeAspetta);
        p.prova_scatta_alle(t + S(2));
        assert_eq!(mostra_a(&p, t + S(2)), Mostra::Attenzione { voce_id: "prova.claude-aspetta".into() });
        assert_eq!(toast() - prima, 1);
        p.prova_tipo(TipoAvviso::CasaIrraggiungibile);
        p.prova_scatta_alle(t + S(4));
        assert_eq!(mostra_a(&p, t + S(4)), Mostra::Attenzione { voce_id: "prova.casa-irraggiungibile".into() }, "anche la seconda è larga");
        assert_eq!(toast() - prima, 2);
        p.prova_tipo(TipoAvviso::ClaudeAspetta);
        p.prova_scatta_alle(t + S(6));
        assert_eq!(voci_di_prova(&p).len(), 2, "la vecchia si è tolta: una voce per tipo");
        assert_eq!(p.attese.borrow().voce("prova.claude-aspetta").map(|v| v.creata), Some(t + S(6)), "è la nuova");
        assert_eq!(toast() - prima, 3, "di nuovo il toast");
        assert_eq!(mostra_a(&p, t + S(6)), Mostra::Attenzione { voce_id: "prova.claude-aspetta".into() }, "e di nuovo la pillola");
    }

    /// Review Focus 4: una prova mentre c'è un permesso vero. La pillola resta sul permesso vero, il
    /// bloccante più vecchio, con la prova fra gli «altri»; la prova non ha né dati di permesso né
    /// «Consenti»; il suo «Archivia» toglie solo lei.
    #[test]
    fn prova_non_copre_un_permesso_vero() {
        let (_s, p, _pillola, _d) = ponte_di_prova();
        let t = Instant::now();
        p.claude_permesso(7, chiede("s1"), None, 1, t);
        let vero = claude::id_voce_permesso(7);
        p.prova_tipo(TipoAvviso::Permesso);
        p.prova_scatta_alle(t + S(2));
        let prova = "prova.permesso";
        assert!(in_coda(&p, prova) && in_coda(&p, &vero));
        assert_eq!(p.attese.borrow().tipo(prova), Some(TipoAvviso::Permesso));
        assert_eq!(mostra_a(&p, t + S(3)), Mostra::Bloccante { voce_id: vero.clone(), altri: 1 });
        let v = p.attese.borrow().voce(prova).cloned().expect("la prova");
        assert_eq!((v.permesso, v.pulsanti.len(), v.pulsanti.iter().any(|b| b.delicato)), (None, 1, false));
        p.azione(prova, attenzione::PULSANTE_ARCHIVIA);
        assert!(!presente(&p, prova), "la prova se ne va");
        assert!(in_coda(&p, &vero), "il permesso vero resta");
        assert_eq!(mostra_a(&p, t + S(4)), Mostra::Bloccante { voce_id: vero, altri: 0 });
    }

    /// D19, P19: «Focus finito» ha solo il fatto finto, per 30 s, nessuna voce nella Coda, e il suo
    /// suono passa da `avvisa_fatto` (senza toast); un clic sulla pillola porta alla Coda. «Claude
    /// ha finito» ha la voce nella Coda (che non si allarga) e il fatto in pillola, col nome
    /// «Prova · …»; il suo suono è quello del toast della voce, non `avvisa_fatto`. (Una seconda
    /// richiesta dopo il toast la scarterebbe comunque il `Suonatore`: P19 vale per costruzione.)
    #[test]
    fn prova_di_un_fatto_per_trenta_secondi() {
        let config = r#"{"avvisi": {"suoni": true, "regole": {
            "focus-finito": {"suono": true},
            "claude-finito": {"dove": "pillola-windows", "suono": true}
        }}}"#;
        let (_s, p, _pillola, _d) = ponte_di_prova_con(Some(config));
        let t = Instant::now();
        let (s0, x0) = (toast_sonori(), suoni_soli());
        p.prova_tipo(TipoAvviso::FocusFinito);
        p.prova_scatta_alle(t + S(2));
        assert!(matches!(mostra_a(&p, t + S(2)), Mostra::Fatto { ref id, .. } if id == "prova.focus-finito"));
        assert_eq!(p.mostrato.borrow().as_ref().map(|v| v.nome.clone()).as_deref(), Some("Prova · Focus finito"));
        assert_eq!(p.apertura_dalla_pillola(true), crate::ponte::DallaPillola::Vista("coda"), "il clic porta alla Coda");
        assert!(voci_di_prova(&p).is_empty(), "nessuna voce nella Coda");
        assert_eq!((toast_sonori() - s0, suoni_soli() - x0), (0, 1), "il suono del fatto, senza toast");
        assert!(p.sveglia_fatto_di_prova.running(), "la sveglia singola della fine del fatto");
        assert!(matches!(mostra_a(&p, t + S(31)), Mostra::Fatto { .. }), "a 31 s c'è ancora");
        assert!(!matches!(mostra_a(&p, t + S(32)), Mostra::Fatto { .. }), "a 32 s non c'è più");
        // «Claude ha finito»: la voce nella Coda e il fatto in pillola.
        p.prova_tipo(TipoAvviso::ClaudeFinito);
        p.prova_scatta_alle(t + S(40));
        assert!(in_coda(&p, "prova.claude-finito"));
        assert_eq!(p.attese.borrow().larga("prova.claude-finito"), None, "la voce del fatto non si allarga");
        assert!(matches!(mostra_a(&p, t + S(40)), Mostra::Fatto { ref id, .. } if id == "prova.claude-finito"));
        assert_eq!(p.mostrato.borrow().as_ref().map(|v| v.nome.clone()).as_deref(), Some("Prova · Claude ha finito"));
        assert_eq!((toast_sonori() - s0, suoni_soli() - x0), (1, 1), "un suono, col toast della voce");
    }

    /// «Prova» della finestra collegata dal ponte (`collega_avvisi` registra `prova-avviso`): un tipo
    /// senza riga non fa nulla, uno con la riga arma la prova.
    #[test]
    fn prova_dalla_finestra_collegata() {
        let (_s, p, _pillola, _d) = ponte_di_prova();
        let f = finestra(&p);
        f.invoke_prova_avviso("documenti-revisione".into());
        assert_eq!(p.prova_in_arrivo.get(), None);
        assert!(!p.sveglia_prova.running());
        f.invoke_prova_avviso("casa-irraggiungibile".into());
        assert_eq!(p.prova_in_arrivo.get(), Some(TipoAvviso::CasaIrraggiungibile));
        assert!(p.sveglia_prova.running());
        p.prova_scatta_alle(Instant::now());
        assert!(presente(&p, "prova.casa-irraggiungibile"));
    }

    /// H2-3: la «Prova» dalla finestra vale solo per un tipo che ha una riga adesso: un id
    /// sconosciuto, un tipo non ancora acceso, il Focus, l'Agenda, la Mail o Disco spenti non fanno nulla.
    #[test]
    fn prova_solo_per_i_tipi_con_una_riga() {
        let (_s, p, _pillola, _d) = ponte_di_prova();
        p.cambia_modulo_attivo("focus", false);
        p.cambia_modulo_attivo("agenda", false);
        p.cambia_modulo_attivo("mail", false);
        for id in ["boh", "", "PERMESSO", "documenti-revisione", "mail-nuove", "disco-proposte", "disco-spazio", "agenda-evento", "focus-finito", "prova.permesso"] {
            p.prova_dalla_finestra(id);
            assert_eq!(p.prova_in_arrivo.get(), None, "{id:?}");
            assert!(!p.sveglia_prova.running(), "{id:?}");
        }
        p.prova_dalla_finestra("casa-irraggiungibile");
        assert_eq!(p.prova_in_arrivo.get(), Some(TipoAvviso::CasaIrraggiungibile));
        assert!(p.sveglia_prova.running());
        p.prova_scatta_alle(Instant::now());
        assert!(presente(&p, "prova.casa-irraggiungibile"));
        assert!(!p.sveglia_prova.running());
    }
}
