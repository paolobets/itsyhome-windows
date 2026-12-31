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

use super::registro::ordine_completo;
use super::{Identita, Riassunto};
use crate::arbitro::{Attivita, Fatto};
use crate::{InterruttoreModuloUi, RigaOrdineUi};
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

/// I moduli che si possono spegnere (D4): solo i nuovi, Focus, Musica, Agenda, Mail e Disco. Agenti, Casa, PC e
/// Collegamenti restano sempre accesi (spegnere Agenti spegnerebbe i permessi di Claude): in F6 si
/// ordinano come gli altri, e basta.
pub fn spegnibile(id: &str) -> bool {
    matches!(id, "focus" | "musica" | "agenda" | "mail" | "disco")
}

/// Se un modulo che la configurazione non nomina è acceso. Disco no (I2): legge i file della persona, quindi lo accende
/// lei, e chi aggiorna isola lo trova spento.
pub fn acceso_di_serie(id: &str) -> bool {
    id != "disco"
}

/// Il modulo è acceso secondo la configurazione: quelli che non si spengono sempre; gli altri
/// come dice la prima voce che li nomina, o [`acceso_di_serie`] se nessuna li nomina.
pub fn attivo(config: &[ConfigModulo], id: &str) -> bool {
    !spegnibile(id) || config.iter().find(|c| c.id == id).map_or(acceso_di_serie(id), |c| c.attivo)
}

/// Gli interruttori del giro di benvenuto: un modulo spegnibile fra quelli dati (per il
/// ponte quelli del registro, cioè `disponibili()`), nell'ordine predefinito, acceso o no.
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

/// Le righe di Impostazioni › Isola › Moduli (F6, D7): tutti i moduli dati, anche gli spenti, nell'ordine
/// dell'utente.
pub fn righe_ordine(config: &[ConfigModulo], moduli: &[&'static Identita]) -> Vec<RigaOrdineUi> {
    let ordine = ordine_completo(config, moduli);
    ordine
        .iter()
        .enumerate()
        .map(|(i, m)| RigaOrdineUi {
            id: m.id.into(),
            nome: m.nome.into(),
            descrizione: descrizione(m.id).into(),
            spegnibile: spegnibile(m.id),
            acceso: attivo(config, m.id),
            primo: i == 0,
            ultimo: i + 1 == ordine.len(),
        })
        .collect()
}

/// La riga sotto il nome di un modulo: che cosa fa il modulo e dove si vede.
fn descrizione(id: &str) -> &'static str {
    match id {
        "focus" => "Timer e modalità per concentrarti.",
        "musica" => "Cosa suona sul PC, nella Panoramica e nella pillola.",
        "agenda" => "Il prossimo impegno di Google Calendar, nella Panoramica e nella pillola.",
        "mail" => "Quante mail hai da leggere in Gmail, nella Panoramica.",
        "disco" => "Tiene in ordine il PC e libera spazio.",
        "agenti" => "Le sessioni di Claude Code e i permessi da dare.",
        "casa" => "Luci, clima e scene di Home Assistant.",
        "pc" => "Processore, memoria, rete e volume di questo PC.",
        "collegamenti" => "Le pagine che apri più spesso.",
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
        assert!(spegnibile("agenda") && spegnibile("mail") && spegnibile("disco"));
        for id in ["agenti", "casa", "pc", "collegamenti", "claude", "", "prova1"] {
            assert!(!spegnibile(id), "«{id}» resta sempre acceso");
        }
    }

    /// Acceso di serie, tranne Disco; spento solo se la configurazione lo dice e il modulo si può spegnere.
    #[test]
    fn attivo_dalla_configurazione() {
        let voce = |id: &str, attivo| ConfigModulo { id: id.into(), fissato: true, attivo, extra: Extra::new() };
        assert!(attivo(&[], "musica"));
        assert!(!attivo(&[voce("musica", false)], "musica"));
        assert!(attivo(&[voce("musica", true), voce("musica", false)], "musica"), "vale la prima voce");
        assert!(attivo(&[voce("agenti", false), voce("casa", false)], "agenti"), "Agenti non si spegne");
        // Un file di prima, coi moduli di prima: Disco resta spento, anche se se ne cambia un altro.
        let di_prima = ["agenti", "focus", "musica", "casa", "pc", "collegamenti", "agenda", "mail"].map(|id| voce(id, true));
        assert!(!attivo(&[], "disco") && !attivo(&di_prima, "disco"));
        for dopo in [crate::moduli::registro::con_attivo(&di_prima, disponibili(), "musica", false), crate::moduli::registro::sposta(&di_prima, disponibili(), "mail", true)] {
            assert!(!attivo(&dopo, "disco") && attivo(&dopo, "mail"));
        }
        assert!(attivo(&[voce("disco", true)], "disco"));
    }

    /// F6, D7: tutti i moduli, anche gli spenti, nell'ordine scelto; l'interruttore solo a chi si spegne; ognuno
    /// dice che cosa fa.
    #[test]
    fn righe_di_tutti_i_moduli_nell_ordine() {
        use crate::moduli::{AGENTI, CASA, COLLEGAMENTI, MUSICA, PC};
        let moduli = [&AGENTI, &MUSICA, &CASA, &PC, &COLLEGAMENTI];
        let voce = |id: &str, attivo| ConfigModulo { id: id.into(), fissato: true, attivo, extra: Extra::new() };
        let righe = righe_ordine(&[voce("casa", true), voce("musica", false), voce("futuro", true), voce("claude", true)], &moduli);
        let dette: Vec<_> = righe.iter().map(|r| (r.id.as_str(), r.nome.as_str(), r.spegnibile, r.acceso, r.primo, r.ultimo)).collect();
        assert_eq!(
            dette,
            [
                ("casa", "Casa", false, true, true, false),
                ("pc", "PC", false, true, false, false),
                ("collegamenti", "Collegamenti", false, true, false, false),
                ("musica", "Musica", true, false, false, false),
                ("agenti", "Agenti", false, true, false, true),
            ]
        );
        let descrizione = |id: &str| righe.iter().find(|r| r.id == id).map(|r| r.descrizione.to_string()).unwrap();
        assert_eq!(descrizione("agenti"), "Le sessioni di Claude Code e i permessi da dare.");
        assert_eq!(descrizione("casa"), "Luci, clima e scene di Home Assistant.");
        assert_eq!(descrizione("pc"), "Processore, memoria, rete e volume di questo PC.");
        assert_eq!(descrizione("collegamenti"), "Le pagine che apri più spesso.");
        assert!(righe_ordine(&[], disponibili()).iter().all(|r| !r.descrizione.is_empty()), "tutti quelli veri");
    }

    /// Gli interruttori esistono solo per i moduli spegnibili disponibili, nell'ordine predefinito:
    /// Focus, Musica, Agenda, Mail e Disco su Windows, il solo Focus altrove (D1).
    #[test]
    fn interruttori_dei_moduli_spegnibili() {
        let tutti = interruttori(&[], disponibili());
        let spento = interruttori(&[ConfigModulo { id: "musica".into(), fissato: true, attivo: false, extra: Extra::new() }], disponibili());
        let ids: Vec<&str> = tutti.iter().map(|i| i.id.as_str()).collect();
        assert_eq!(ids, if cfg!(windows) { vec!["focus", "musica", "agenda", "mail", "disco"] } else { vec!["focus"] });
        assert_eq!((tutti[0].nome.as_str(), tutti[0].acceso), ("Focus", true));
        assert_eq!(tutti[0].descrizione, "Timer e modalità per concentrarti.");
        if cfg!(windows) {
            assert_eq!((tutti[1].nome.as_str(), tutti[1].acceso), ("Musica", true));
            assert_eq!(tutti[1].descrizione, "Cosa suona sul PC, nella Panoramica e nella pillola.");
            assert_eq!((tutti[2].nome.as_str(), tutti[2].acceso), ("Agenda", true));
            assert_eq!(tutti[2].descrizione, "Il prossimo impegno di Google Calendar, nella Panoramica e nella pillola.");
            assert_eq!((tutti[3].nome.as_str(), tutti[3].acceso), ("Mail", true));
            assert_eq!(tutti[3].descrizione, "Quante mail hai da leggere in Gmail, nella Panoramica.");
            assert_eq!((tutti[4].nome.as_str(), tutti[4].acceso), ("Disco", false));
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
