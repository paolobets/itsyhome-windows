//! La guardia dell'azione delicata (ridisegno F5, Task 6; spec §5.7): garage, cancelli e serrature
//! si muovono solo se l'utente ha tenuto premuto **4 secondi di fila** sullo stesso elemento. Il
//! riempimento di `ui/guscio/tieni.slint` è solo l'aspetto; la guardia vera sta qui: l'interfaccia
//! dice «premuto» e «completato», ma agisce solo chi ha visto la pressione da almeno `TIENI_PER`
//! (`conferma`). Un rilascio, un cambio di stato dell'elemento o una nuova pressione azzerano il
//! conto: due pressioni brevi non si sommano mai.

use std::time::{Duration, Instant};

/// Quanto va tenuto premuto.
pub const TIENI_PER: Duration = Duration::from_secs(4);

/// Com'è finito un «completato» dell'interfaccia (`Ponte::tieni_completato`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Esito {
    /// La guardia ha detto no (pressione troppo breve, altro elemento, azione cambiata): nulla è successo.
    Rifiutata,
    /// Pressione valida ma nessuno sa ancora eseguire quell'azione (oggi nessun modulo ne ha una).
    SenzaEsecutore,
    /// Pressione valida e azione eseguita.
    Eseguita,
}

/// Cosa è premuto adesso: l'id dell'elemento e da quando.
#[derive(Debug, Default)]
pub struct Delicata {
    premuto: Option<(String, Instant)>,
}

impl Delicata {
    /// Inizia una pressione su `id`: una nuova pressione riparte sempre da zero, anche sullo stesso
    /// elemento.
    pub fn premi(&mut self, id: &str, ora: Instant) {
        self.premuto = Some((id.to_owned(), ora));
    }

    /// Il rilascio (o l'uscita del puntatore, o la chiusura del pannello): non resta nulla.
    pub fn rilascia(&mut self) {
        self.premuto = None;
    }

    /// L'elemento `id` è cambiato o è sparito: se era quello premuto, la pressione non vale più.
    pub fn annulla_se(&mut self, id: &str) {
        if self.premuto.as_ref().is_some_and(|(premuto, _)| premuto == id) {
            self.premuto = None;
        }
    }

    /// L'id premuto adesso, se c'è (per chi deve decidere se un elemento è ancora quello).
    pub fn premuto(&self) -> Option<&str> {
        self.premuto.as_ref().map(|(id, _)| id.as_str())
    }

    /// Vero una sola volta: se `id` è premuto da almeno `TIENI_PER` a `ora`. Qualunque risposta
    /// azzera la pressione: per ripetere serve tenere premuto di nuovo.
    pub fn conferma(&mut self, id: &str, ora: Instant) -> bool {
        match self.premuto.take() {
            Some((premuto, dal)) => premuto == id && ora.checked_duration_since(dal).is_some_and(|t| t >= TIENI_PER),
            None => false,
        }
    }
}

#[cfg(test)]
mod test {
    use super::*;

    fn s(n: f32) -> Duration {
        Duration::from_secs_f32(n)
    }

    #[test]
    fn rilascio_prima_di_4_s_non_agisce() {
        let (mut d, t) = (Delicata::default(), Instant::now());
        d.premi("garage", t);
        d.rilascia();
        assert!(!d.conferma("garage", t + TIENI_PER), "dopo il rilascio il «completato» non vale");
        // E senza rilascio ma a 3,9 s: troppo presto.
        d.premi("garage", t);
        assert!(!d.conferma("garage", t + s(3.9)));
    }

    #[test]
    fn quattro_secondi_agisce() {
        let (mut d, t) = (Delicata::default(), Instant::now());
        d.premi("garage", t);
        assert!(d.conferma("garage", t + TIENI_PER));
        assert!(!d.conferma("garage", t + TIENI_PER), "una sola volta per pressione");
        assert!(!d.conferma("garage", t + s(9.0)));
    }

    #[test]
    fn pressioni_brevi_non_si_sommano() {
        let (mut d, t) = (Delicata::default(), Instant::now());
        d.premi("garage", t);
        d.rilascia();
        d.premi("garage", t + s(2.5));
        assert!(!d.conferma("garage", t + s(4.5)), "2 s + 2 s non fanno 4 s");
        // Neanche senza rilascio in mezzo: una nuova pressione riparte da zero.
        d.premi("garage", t);
        d.premi("garage", t + s(3.0));
        assert!(!d.conferma("garage", t + s(5.0)));
    }

    #[test]
    fn altro_id_non_conferma() {
        let (mut d, t) = (Delicata::default(), Instant::now());
        d.premi("garage", t);
        assert!(!d.conferma("cancello", t + s(5.0)));
        assert!(!d.conferma("garage", t + s(5.0)), "anche la pressione giusta è stata consumata");
        d.premi("garage", t);
        d.premi("cancello", t + s(1.0));
        assert!(!d.conferma("garage", t + s(6.0)), "la pressione sul cancello ha preso il posto");
    }

    #[test]
    fn cambio_di_stato_annulla() {
        let (mut d, t) = (Delicata::default(), Instant::now());
        d.premi("garage", t);
        d.annulla_se("garage");
        assert_eq!(d.premuto(), None);
        assert!(!d.conferma("garage", t + s(5.0)));
        // Un altro elemento che cambia non tocca la pressione.
        d.premi("garage", t);
        d.annulla_se("cancello");
        assert_eq!(d.premuto(), Some("garage"));
        assert!(d.conferma("garage", t + s(5.0)));
    }

    #[test]
    fn senza_pressione_non_conferma() {
        let (mut d, t) = (Delicata::default(), Instant::now());
        assert!(!d.conferma("garage", t + s(10.0)));
    }
}
