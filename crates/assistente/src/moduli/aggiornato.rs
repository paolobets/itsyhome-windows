//! Il sotto-testo tenue della sintesi di una pagina: «aggiornato ora», «aggiornato poco fa»,
//! «aggiornato alle 09:12» (Giro grafico, Task 7, A21; spec §5.6 «fatto + sotto-testo tenue»).
//!
//! Niente conto dei secondi: il testo ha tre gradini e cambia solo passando dall'uno all'altro, così
//! a riposo non si ridisegna nulla al secondo. Il gradino lo rinnova la scrittura della pagina (un
//! dato nuovo, o il cambio di minuto dell'orologio che c'è già): nessun timer nuovo. Per questo a
//! riposo «aggiornato ora» può restare fino a circa 60 s: «poco fa» compare solo se il minuto scatta
//! fra i 10 e i 59 s di età, e l'ora fissa al primo rinnovo oltre il minuto.

use std::time::Duration;

/// Fino a questa età il dato è «ora».
const ORA: Duration = Duration::from_secs(10);
/// Da questa età in poi il dato si dice con la sua ora («alle 09:12»); prima, «poco fa».
const UN_MINUTO: Duration = Duration::from_secs(60);

/// Il sotto-testo per un dato di età `eta`, arrivato alle `alle` («HH:MM»). Scelta dei gradini
/// intermedi: fra 10 e 59 secondi «poco fa» (mai «2 s fa», che a ogni secondo sarebbe un testo
/// nuovo); oltre il minuto l'ora del dato, che non cambia più.
pub fn sotto_aggiornamento(eta: Duration, alle: &str) -> String {
    if eta < ORA {
        "aggiornato ora".into()
    } else if eta < UN_MINUTO {
        "aggiornato poco fa".into()
    } else {
        format!("aggiornato alle {alle}")
    }
}

#[cfg(test)]
mod test {
    use super::*;

    /// I tre gradini, e fra un gradino e l'altro il testo non cambia: 0..9 s uguale, 10..59 s
    /// uguale, poi l'ora fissa per sempre.
    #[test]
    fn tre_gradini_senza_il_conto_dei_secondi() {
        let testo = |s: u64| sotto_aggiornamento(Duration::from_secs(s), "09:12");
        assert_eq!(testo(0), "aggiornato ora");
        assert!((0..10).all(|s| testo(s) == "aggiornato ora"));
        assert!((10..60).all(|s| testo(s) == "aggiornato poco fa"));
        assert!((60..4000).all(|s| testo(s) == "aggiornato alle 09:12"));
    }
}
