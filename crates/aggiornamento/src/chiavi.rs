//! Le chiavi pubbliche Ed25519 con cui si verifica un rilascio. Al più due, per la rotazione.
//! Vuoto finché la chiave non nasce (D3): senza chiavi l'aggiornamento è inerte. Qui non entra
//! mai una chiave di prova.

pub const CHIAVI: &[[u8; 32]] = &[];

#[cfg(test)]
mod test {
    use super::*;
    use crate::prova;

    /// Al più due, nessuna ripetuta, nessuna di prova.
    fn elenco_sano(chiavi: &[[u8; 32]]) -> bool {
        let di_prova = [prova::pubblica(&prova::SEME), prova::pubblica(&prova::ALTRO_SEME)];
        chiavi.len() <= 2 && chiavi.iter().enumerate().all(|(n, c)| !di_prova.contains(c) && !chiavi[..n].contains(c))
    }

    #[test]
    fn chiavi_senza_prova() {
        assert!(elenco_sano(CHIAVI));
    }

    /// Con l'elenco vuoto la prova qui sopra passa da sola: qui si vede che il controllo boccia.
    #[test]
    fn il_controllo_delle_chiavi_boccia() {
        let (a, b, c) = ([1; 32], [2; 32], [3; 32]);
        assert!(elenco_sano(&[]) && elenco_sano(&[a]) && elenco_sano(&[a, b]));
        assert!(!elenco_sano(&[a, b, c]));
        assert!(!elenco_sano(&[a, a]));
        assert!(!elenco_sano(&[a, prova::pubblica(&prova::SEME)]));
        assert!(!elenco_sano(&[prova::pubblica(&prova::ALTRO_SEME)]));
    }
}
