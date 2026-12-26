//! I byte segreti: token, codici, segreto del client. Li usa anche la cassaforte dell'assistente.

use zeroize::Zeroizing;

/// Byte segreti: azzerati al Drop, `Debug` senza il valore, niente `Display`, niente `Clone`.
pub struct Segreto(Zeroizing<Vec<u8>>);

impl Segreto {
    pub fn nuovo(v: Vec<u8>) -> Segreto {
        Segreto(Zeroizing::new(v))
    }

    pub fn byte(&self) -> &[u8] {
        &self.0
    }

    /// Il segreto come testo; `None` se non è UTF-8.
    pub fn testo(&self) -> Option<&str> {
        std::str::from_utf8(&self.0).ok()
    }
}

impl std::fmt::Debug for Segreto {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Segreto(…)")
    }
}

#[cfg(test)]
mod test {
    use super::*;

    const VALORE: &[u8] = b"1//finto-refresh-token-di-prova";

    fn segreto(v: &[u8]) -> Segreto {
        Segreto::nuovo(v.to_vec())
    }

    /// H3-5: né il testo né i byte del segreto escono dal `Debug`.
    #[test]
    fn segreto_senza_valore_nel_debug() {
        let byte = format!("{VALORE:?}");
        let byte = byte.trim_matches(['[', ']']);
        for testo in [format!("{:?}", segreto(VALORE)), format!("{:?}", Some(segreto(VALORE))), format!("{:#?}", segreto(VALORE))] {
            assert!(testo.contains("Segreto(…)"), "{testo}");
            assert!(!testo.contains("finto-refresh") && !testo.contains(byte), "{testo}");
        }
        assert_eq!(segreto(VALORE).testo().map(str::as_bytes), Some(VALORE));
        assert_eq!(segreto(&[0xFF]).testo(), None);
    }
}
