//! Lo stato «fuori servizio» è uguale ovunque (Giro grafico, Task 11a, voce 4): Casa scollegata,
//! Claude Code da aggiornare e HIRIS non disponibile dicono la stessa cosa con le stesse parti, e le
//! disegna lo stesso componente (`StatoPagina` in `ui/guscio/pagina.slint`):
//!
//! - la frase con l'**età** («Casa non raggiungibile da 6 min»);
//! - il **motivo** se c'è («nessuna risposta da 192.168.1.95:8123»);
//! - l'azione consigliata, bianca (l'unica: «Riprova», che dice «Provo…» e poi l'esito, «Ancora
//!   nessuna risposta · 09:23», o la pagina torna da sola), e «Impostazioni di …» grigio che apre la
//!   sezione giusta.
//!
//! L'età si scrive a minuti: la pagina e la carta della Panoramica la ricavano dalla stessa durata
//! con la stessa funzione (`da_quanto`) e cambiano solo al cambio di minuto già esistente
//! (`aggiorna_ora`): nessun timer nuovo, nessun conto dei secondi.

use crate::{StatoPaginaUi, TipoStatoPaginaUi};
use std::time::Duration;

/// Da quanto un modulo non risponde, a parole: «da 6 min», «da 1 h 5 min». Sotto il minuto niente:
/// un «da 0 min» direbbe il falso o niente.
pub fn da_quanto(da: Duration) -> Option<String> {
    let minuti = da.as_secs() / 60;
    match minuti {
        0 => None,
        1..=59 => Some(format!("da {minuti} min")),
        _ if minuti.is_multiple_of(60) => Some(format!("da {} h", minuti / 60)),
        _ => Some(format!("da {} h {} min", minuti / 60, minuti % 60)),
    }
}

/// La frase con l'età: «Casa non raggiungibile da 6 min» (senza età, la frase sola).
pub fn frase_con_eta(cosa: &str, eta: Option<&str>) -> String {
    eta.map_or_else(|| cosa.to_owned(), |e| format!("{cosa} {e}"))
}

/// Il motivo, se si conosce l'indirizzo che non risponde.
pub fn nessuna_risposta_da(indirizzo: &str) -> String {
    format!("nessuna risposta da {indirizzo}")
}

/// L'esito di un «Riprova» senza risposta: «Ancora nessuna risposta · 09:23» (l'ora, se la si sa).
pub fn ancora_nessuna_risposta(ora: &str) -> String {
    if ora.is_empty() {
        "Ancora nessuna risposta".to_owned()
    } else {
        format!("Ancora nessuna risposta · {ora}")
    }
}

/// Le parti di uno stato fuori servizio.
pub struct Quadro<'a> {
    /// Cosa non va, a parole («Casa non raggiungibile»).
    pub cosa: &'a str,
    /// Da quanto, già a parole («da 6 min»).
    pub eta: Option<String>,
    /// La riga sotto la frase: il motivo, o l'esito dell'ultimo tentativo; vuota se non c'è.
    pub sotto: String,
    /// L'azione consigliata (l'unica bianca): id e testo; `occupata` = «Provo…», il pulsante c'è ma
    /// non si preme.
    pub azione: (&'a str, &'a str),
    pub occupata: bool,
    /// L'azione è un «Riprova» (la pagina le dà l'icona della ricarica).
    pub riprova: bool,
    /// «Impostazioni di …», grigia, se la sezione c'è.
    pub impostazioni: Option<(&'a str, &'a str)>,
}

/// La pagina fuori servizio, la stessa per ogni modulo.
pub fn pagina(q: Quadro) -> StatoPaginaUi {
    let (azione2_id, azione2_testo) = q.impostazioni.unwrap_or(("", ""));
    StatoPaginaUi {
        tipo: TipoStatoPaginaUi::FuoriServizio,
        frase: frase_con_eta(q.cosa, q.eta.as_deref()).into(),
        sotto: q.sotto.into(),
        azione_id: q.azione.0.into(),
        azione_testo: q.azione.1.into(),
        azione2_id: azione2_id.into(),
        azione2_testo: azione2_testo.into(),
        azione_occupata: q.occupata,
        azione_ricarica: q.riprova,
        ..Default::default()
    }
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn l_eta_a_minuti_e_ore() {
        assert_eq!(da_quanto(Duration::from_secs(10)), None, "sotto il minuto niente");
        assert_eq!(da_quanto(Duration::from_secs(6 * 60 + 59)).as_deref(), Some("da 6 min"));
        assert_eq!(da_quanto(Duration::from_secs(59 * 60 + 59)).as_deref(), Some("da 59 min"));
        assert_eq!(da_quanto(Duration::from_secs(3600)).as_deref(), Some("da 1 h"));
        assert_eq!(da_quanto(Duration::from_secs(3600 + 5 * 60)).as_deref(), Some("da 1 h 5 min"));
        assert_eq!(frase_con_eta("Casa non raggiungibile", Some("da 6 min")), "Casa non raggiungibile da 6 min");
        assert_eq!(frase_con_eta("Casa non raggiungibile", None), "Casa non raggiungibile");
    }

    #[test]
    fn motivo_ed_esito() {
        assert_eq!(nessuna_risposta_da("127.0.0.1:18181"), "nessuna risposta da 127.0.0.1:18181");
        assert_eq!(ancora_nessuna_risposta("09:23"), "Ancora nessuna risposta · 09:23");
        assert_eq!(ancora_nessuna_risposta(""), "Ancora nessuna risposta");
    }

    #[test]
    fn la_pagina_ha_le_stesse_parti_per_ogni_modulo() {
        let p = pagina(Quadro {
            cosa: "Casa non raggiungibile",
            eta: Some("da 6 min".into()),
            sotto: nessuna_risposta_da("127.0.0.1:18181"),
            azione: ("casa.riprova", "Riprova"),
            occupata: false,
            riprova: true,
            impostazioni: Some(("casa.impostazioni", "Impostazioni di Casa")),
        });
        assert_eq!(p.tipo, TipoStatoPaginaUi::FuoriServizio);
        assert_eq!((p.frase.as_str(), p.sotto.as_str()), ("Casa non raggiungibile da 6 min", "nessuna risposta da 127.0.0.1:18181"));
        assert_eq!((p.azione_id.as_str(), p.azione_testo.as_str(), p.azione_occupata), ("casa.riprova", "Riprova", false));
        assert!(p.azione_ricarica, "l'icona la decide il campo, non il testo");
        assert_eq!((p.azione2_id.as_str(), p.azione2_testo.as_str()), ("casa.impostazioni", "Impostazioni di Casa"));
    }
}
