//! Il rilascio d'emergenza (docs/RILASCIO.md, «Se la chiave è rubata»): una versione che riconosce solo la
//! chiave nuova, firmata con la vecchia perché le isole già installate accettano solo quella.
//!
//! Sta qui e non in `aggiornamento`: isola non deve conoscere la chiave vecchia.

use aggiornamento::Versione;

/// La sola versione che si firma con la chiave vecchia, e quella chiave. `None` sempre, tranne nel commit del
/// rilascio d'emergenza.
pub const PASSAGGIO: Passaggio = None;

pub type Passaggio = Option<(Versione, [u8; 32])>;

pub const AVVISO: &str = "Rilascio d'emergenza: la firma è della chiave vecchia, che questa isola non accetterà più.";

/// Con quali chiavi pubbliche si verifica una versione.
#[derive(Clone, Copy)]
pub struct Chiavi<'a> {
    /// Quelle di `chiavi.rs`.
    pub elenco: &'a [[u8; 32]],
    pub passaggio: Passaggio,
}

impl Chiavi<'_> {
    /// Quelle che possono firmare `v`. Per la versione di passaggio **solo** la vecchia: firmata con la nuova
    /// sarebbe un rilascio che nessuna isola installata accetta.
    pub fn per(&self, v: Versione) -> Vec<[u8; 32]> {
        match self.passaggio {
            Some((sua, vecchia)) if sua == v => vec![vecchia],
            _ => self.elenco.to_vec(),
        }
    }

    pub fn di_passaggio(&self, v: Versione) -> bool {
        self.passaggio.is_some_and(|(sua, _)| sua == v)
    }

    /// Tutte, per quando la versione non si sa ancora: poi si ricontrolla con `per`.
    pub fn tutte(&self) -> Vec<[u8; 32]> {
        self.elenco.iter().copied().chain(self.passaggio.map(|(_, vecchia)| vecchia)).collect()
    }

    /// Il passaggio, se c'è, è scritto bene: senza una chiave nuova, o con la vecchia ancora in `chiavi.rs`,
    /// non fermerebbe chi l'ha rubata.
    pub fn controlla(&self) -> Result<(), String> {
        let Some((v, vecchia)) = self.passaggio else { return Ok(()) };
        if Versione::da_tag(&v.tag()).is_none() {
            return Err(format!("In passaggio.rs la versione {v} non è di isola."));
        }
        if self.elenco.is_empty() || self.elenco.contains(&vecchia) {
            return Err("Con un rilascio d'emergenza in chiavi.rs ci vuole la chiave nuova, e non più la vecchia.".to_owned());
        }
        Ok(())
    }
}

#[cfg(test)]
impl<'a> Chiavi<'a> {
    /// Senza passaggio, come quasi sempre.
    pub fn sole(elenco: &'a [[u8; 32]]) -> Chiavi<'a> {
        Chiavi { elenco, passaggio: None }
    }
}

#[cfg(test)]
mod test {
    use super::*;
    use aggiornamento::prova::{pubblica, ALTRO_SEME, SEME};
    use aggiornamento::CHIAVI;

    fn v(s: &str) -> Versione {
        Versione::leggi(s).unwrap()
    }

    fn sano(c: Chiavi) -> bool {
        let di_prova = [pubblica(&SEME), pubblica(&ALTRO_SEME)];
        c.controlla().is_ok() && !c.passaggio.is_some_and(|(_, k)| di_prova.contains(&k))
    }

    /// Vale anche il giorno dell'emergenza: non chiede che sia vuoto.
    #[test]
    fn quello_vero_e_sano() {
        assert!(sano(Chiavi { elenco: CHIAVI, passaggio: PASSAGGIO }));
    }

    /// Col passaggio vuoto la prova qui sopra passa da sola: qui si vede che il controllo boccia.
    #[test]
    fn il_controllo_boccia() {
        let (vecchia, nuova) = ([1; 32], [2; 32]);
        let con = |elenco: &[[u8; 32]], passaggio| sano(Chiavi { elenco, passaggio });
        assert!(con(&[], None) && con(&[nuova], None) && con(&[nuova], Some((v("3.1.0"), vecchia))));
        assert!(!con(&[], Some((v("3.1.0"), vecchia))), "senza la nuova");
        assert!(!con(&[nuova, vecchia], Some((v("3.1.0"), vecchia))), "la vecchia è rimasta");
        assert!(!con(&[nuova], Some((v("2.1.2"), vecchia))), "non è di isola");
        assert!(!con(&[nuova], Some((v("3.1.0"), pubblica(&SEME)))), "di prova");
    }

    #[test]
    fn la_vecchia_per_una_versione_sola() {
        let (vecchia, nuova) = ([1; 32], [2; 32]);
        let c = Chiavi { elenco: &[nuova], passaggio: Some((v("3.1.0"), vecchia)) };
        assert_eq!(c.per(v("3.1.0")), [vecchia]);
        assert!(c.di_passaggio(v("3.1.0")));
        for altra in ["3.0.9", "3.1.1", "3.2.0"] {
            assert_eq!(c.per(v(altra)), [nuova], "{altra}");
            assert!(!c.di_passaggio(v(altra)), "{altra}");
        }
        let senza = Chiavi { passaggio: None, ..c };
        assert!(senza.per(v("3.1.0")) == [nuova] && senza.tutte() == [nuova] && !senza.di_passaggio(v("3.1.0")));
    }
}
