//! Il contratto comune dei moduli (spec Focus + Musica §6; spec del ridisegno §5.10): un modulo che
//! ha una vita sua (osservatori, thread) la comincia con `avvia` e la finisce con `ferma`, dà il
//! riassunto della carta, esegue le azioni della carta, dice le sue attività per la pillola e,
//! se ne ha bisogno, quando il ponte deve svegliarsi per lui (una sveglia sola, mai un timer
//! continuo).
//!
//! I quattro moduli di F1 (Agenti, Casa, PC, Collegamenti) **non** lo implementano: restano funzioni
//! pure sopra il `Ponte` e sono sempre accesi (D4). Il primo a implementarlo è la Musica (G1.4,
//! `ponte::con_musica::ModuloMusica`), il secondo il Focus (G2.3, `ponte::con_focus::ModuloFocus`):
//! il ponte ne chiede riassunto, attività, fatti e prossimo cambio attraverso questo contratto.

use super::{Identita, Riassunto};
use crate::arbitro::{Attivita, Fatto};
use crate::InterruttoreModuloUi;
use casa_core::config::ConfigModulo;
use std::any::Any;
use std::time::{Duration, Instant};

/// Un modulo con una vita sua. Il ponte lo avvia solo se è acceso nella configurazione e lo ferma
/// (liberando osservatori e thread) quando lo si spegne. `Any`: il ponte ritrova il suo tipo per
/// ciò che non sta nel contratto (le letture del servizio media della Musica).
pub trait Modulo: Any {
    fn identita(&self) -> &'static Identita;
    fn avvia(&mut self);
    fn ferma(&mut self);
    fn riassunto(&self, ora: Instant) -> Riassunto;
    /// Vero se l'ha eseguita (l'id è uno dei suoi).
    fn azione(&mut self, id: &str) -> bool;
    /// I lavori in corso per la pillola (`arbitro`).
    fn attivita(&self, _ora: Instant) -> Vec<Attivita> {
        Vec::new()
    }
    /// Fra quanto il riassunto o le attività cambiano da sé: la sveglia singola del ponte.
    fn prossimo_cambio(&self, _ora: Instant) -> Option<Duration> {
        None
    }
    /// I lavori finiti per la pillola (D3: il Focus finito); il modulo li tiene finché il ponte non
    /// li segna visti (`fatti_visti`). La sfumatura dopo è del ponte.
    fn fatti(&self, _ora: Instant) -> Vec<Fatto> {
        Vec::new()
    }
    /// L'utente ha guardato i fatti (pannello chiuso): il modulo li lascia.
    fn fatti_visti(&mut self) {}
}

/// I moduli che si possono spegnere (D4): solo i nuovi, Focus, Musica, Agenda e Mail. Agenti, Casa, PC e
/// Collegamenti restano sempre accesi (spegnere Agenti spegnerebbe i permessi di Claude; la loro
/// gestione è di F6).
pub fn spegnibile(id: &str) -> bool {
    matches!(id, "focus" | "musica" | "agenda" | "mail")
}

/// Il modulo è acceso secondo la configurazione: quelli che non si spengono sempre; gli altri
/// come dice la prima voce che li nomina, accesi se nessuna li nomina.
pub fn attivo(config: &[ConfigModulo], id: &str) -> bool {
    !spegnibile(id) || config.iter().find(|c| c.id == id).is_none_or(|c| c.attivo)
}

/// Gli interruttori di Impostazioni › Isola › Moduli: un modulo spegnibile fra quelli dati (per il
/// ponte quelli del registro, cioè `disponibili()`), nell'ordine predefinito, acceso o no. Vuoto
/// dove non ce n'è nessuno (allora il gruppo «MODULI» non c'è); dal Focus (G2.3) c'è ovunque.
pub fn interruttori(config: &[ConfigModulo], moduli: &[&'static Identita]) -> Vec<InterruttoreModuloUi> {
    moduli
        .iter()
        .filter(|m| spegnibile(m.id))
        .map(|m| InterruttoreModuloUi {
            id: m.id.into(),
            nome: m.nome.into(),
            descrizione: descrizione(m.id).into(),
            acceso: attivo(config, m.id),
        })
        .collect()
}

/// La riga sotto il nome dell'interruttore: che cosa fa il modulo e dove si vede.
fn descrizione(id: &str) -> &'static str {
    match id {
        "focus" => "Timer e modalità per concentrarti.",
        "musica" => "Cosa suona sul PC, nella Panoramica e nella pillola.",
        "agenda" => "Il prossimo impegno di Google Calendar, nella Panoramica e nella pillola.",
        "mail" => "Quante mail hai da leggere in Gmail, nella Panoramica.",
        _ => "",
    }
}

#[cfg(test)]
mod test {
    use super::*;
    use casa_core::config::Extra;
    use crate::moduli::disponibili;

    #[test]
    fn spegnibili_solo_i_nuovi() {
        assert!(spegnibile("musica"));
        assert!(spegnibile("focus"));
        assert!(spegnibile("agenda") && spegnibile("mail"));
        for id in ["agenti", "casa", "pc", "collegamenti", "claude", "", "prova1"] {
            assert!(!spegnibile(id), "«{id}» resta sempre acceso");
        }
    }

    /// Acceso di serie; spento solo se la configurazione lo dice e il modulo si può spegnere.
    #[test]
    fn attivo_dalla_configurazione() {
        let voce = |id: &str, attivo| ConfigModulo { id: id.into(), fissato: true, attivo, extra: Extra::new() };
        assert!(attivo(&[], "musica"));
        assert!(!attivo(&[voce("musica", false)], "musica"));
        assert!(attivo(&[voce("musica", true), voce("musica", false)], "musica"), "vale la prima voce");
        assert!(attivo(&[voce("agenti", false), voce("casa", false)], "agenti"), "Agenti non si spegne");
    }

    /// Gli interruttori esistono solo per i moduli spegnibili disponibili, nell'ordine predefinito:
    /// Focus, Musica, Agenda e Mail su Windows, il solo Focus altrove (D1).
    #[test]
    fn interruttori_dei_moduli_spegnibili() {
        let tutti = interruttori(&[], disponibili());
        let spento = interruttori(&[ConfigModulo { id: "musica".into(), fissato: true, attivo: false, extra: Extra::new() }], disponibili());
        let ids: Vec<&str> = tutti.iter().map(|i| i.id.as_str()).collect();
        assert_eq!(ids, if cfg!(windows) { vec!["focus", "musica", "agenda", "mail"] } else { vec!["focus"] });
        assert_eq!((tutti[0].nome.as_str(), tutti[0].acceso), ("Focus", true));
        assert_eq!(tutti[0].descrizione, "Timer e modalità per concentrarti.");
        if cfg!(windows) {
            assert_eq!((tutti[1].nome.as_str(), tutti[1].acceso), ("Musica", true));
            assert_eq!(tutti[1].descrizione, "Cosa suona sul PC, nella Panoramica e nella pillola.");
            assert_eq!((tutti[2].nome.as_str(), tutti[2].acceso), ("Agenda", true));
            assert_eq!(tutti[2].descrizione, "Il prossimo impegno di Google Calendar, nella Panoramica e nella pillola.");
            assert_eq!((tutti[3].nome.as_str(), tutti[3].acceso), ("Mail", true));
            assert_eq!(tutti[3].descrizione, "Quante mail hai da leggere in Gmail, nella Panoramica.");
            assert!(spento[0].acceso && !spento[1].acceso && spento[2].acceso && spento[3].acceso, "spenta solo la Musica");
        } else {
            assert!(spento[0].acceso);
        }
        let focus_spento = interruttori(&[ConfigModulo { id: "focus".into(), fissato: true, attivo: false, extra: Extra::new() }], disponibili());
        assert!(!focus_spento[0].acceso);
    }

    /// Un modulo di prova col contratto: i metodi facoltativi dicono «nulla» di serie.
    struct Prova {
        acceso: bool,
    }

    impl Modulo for Prova {
        fn identita(&self) -> &'static Identita {
            crate::moduli::prove(1)[0]
        }
        fn avvia(&mut self) {
            self.acceso = true;
        }
        fn ferma(&mut self) {
            self.acceso = false;
        }
        fn riassunto(&self, _ora: Instant) -> Riassunto {
            Riassunto::primo_avvio(if self.acceso { "Acceso" } else { "Spento" })
        }
        fn azione(&mut self, id: &str) -> bool {
            id == "prova"
        }
    }

    #[test]
    fn contratto_coi_valori_di_serie() {
        let ora = Instant::now();
        let mut m = Prova { acceso: false };
        m.avvia();
        assert_eq!(m.riassunto(ora).sec, "Acceso");
        m.ferma();
        assert_eq!(m.riassunto(ora).sec, "Spento");
        assert!(m.azione("prova") && !m.azione("altro"));
        assert!(m.attivita(ora).is_empty());
        assert_eq!(m.prossimo_cambio(ora), None);
        // D3: niente fatti di serie, e segnarli visti non fa nulla.
        assert!(m.fatti(ora).is_empty());
        m.fatti_visti();
        assert!(m.fatti(ora).is_empty());
        assert_eq!(m.identita().id, "prova1");
    }
}
