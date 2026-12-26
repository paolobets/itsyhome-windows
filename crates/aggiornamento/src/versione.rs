//! La versione del prodotto (D5) e i nomi e i tetti dei file di un rilascio.

/// `X.Y.Z` senza suffissi. L'ordine è quello numerico dei tre campi.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Versione {
    pub maggiore: u32,
    pub minore: u32,
    pub correzione: u32,
}

/// Gli eseguibili di un rilascio (D4), nell'ordine dello scambio (D9).
pub const FILE: [&str; 3] = ["isola-hook.exe", "itsyhome-gestione.exe", "assistente.exe"];
pub const MANIFEST: &str = "isola-manifest.json";
pub const FIRMA: &str = "isola-manifest.json.sig";
pub const TETTO_MANIFEST: usize = 64 * 1024;
/// Il massimo per un file del rilascio.
pub const TETTO_FILE: u64 = 64 << 20;
/// Il massimo per i tre eseguibili insieme. Lo zip non si conta: la spec (§5.4) lo dà «per le
/// persone», e isola scarica solo i tre.
pub const TETTO_TOTALE: u64 = 128 << 20;

/// Lo zip del rilascio.
pub fn nome_zip(v: Versione) -> String {
    format!("isola-{v}-windows-x64.zip")
}

impl std::fmt::Display for Versione {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}.{}.{}", self.maggiore, self.minore, self.correzione)
    }
}

impl Versione {
    /// Esattamente tre numeri separati da punti: niente segni, spazi, zeri davanti o suffissi.
    pub fn leggi(s: &str) -> Option<Self> {
        let mut parti = s.split('.').map(numero);
        let (maggiore, minore, correzione) = (parti.next()??, parti.next()??, parti.next()??);
        parti.next().is_none().then_some(Versione { maggiore, minore, correzione })
    }

    /// Il tag di un rilascio di isola: `v3.X.Y`. Ogni altro tag si ignora (la v2 è Tauri).
    pub fn da_tag(s: &str) -> Option<Self> {
        Self::leggi(s.strip_prefix('v')?).filter(|v| v.maggiore == 3)
    }

    pub fn tag(self) -> String {
        format!("v{self}")
    }
}

/// Un numero della versione. Le cifre si controllano qui: `parse` da solo accetterebbe `+3`.
fn numero(s: &str) -> Option<u32> {
    let cifre = !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    if !cifre || (s.len() > 1 && s.starts_with('0')) {
        return None;
    }
    s.parse().ok()
}

#[cfg(test)]
mod test {
    use super::*;

    fn v(maggiore: u32, minore: u32, correzione: u32) -> Versione {
        Versione { maggiore, minore, correzione }
    }

    #[test]
    fn versione_leggibile() {
        assert_eq!(Versione::leggi("3.0.0"), Some(v(3, 0, 0)));
        assert_eq!(Versione::leggi("3.12.4"), Some(v(3, 12, 4)));
        assert_eq!(Versione::leggi("3.1.4294967295"), Some(v(3, 1, u32::MAX)));
    }

    #[test]
    fn versione_rifiutata() {
        for no in ["", "3.1", "3.1.0.0", "v3.1.0", "3.1.0-beta", "03.1.0", "3.01.0", "3.1.00", "3.1.0 ", " 3.1.0", "+3.1.0", "3.+1.0", "3..0", "3.1.4294967296"] {
            assert_eq!(Versione::leggi(no), None, "{no:?}");
        }
    }

    #[test]
    fn solo_i_tag_della_v3() {
        assert_eq!(Versione::da_tag("v3.1.0"), Some(v(3, 1, 0)));
        for no in ["v2.1.2", "v4.0.0", "3.1.0", "v3.1", "V3.1.0", "vv3.1.0", "v3.1.0-beta"] {
            assert_eq!(Versione::da_tag(no), None, "{no:?}");
        }
    }

    #[test]
    fn ordine_numerico_e_scrittura() {
        assert!(v(3, 10, 0) > v(3, 9, 9));
        assert!(v(3, 1, 10) > v(3, 1, 9));
        assert_eq!(v(3, 1, 0).to_string(), "3.1.0");
        assert_eq!(v(3, 1, 0).tag(), "v3.1.0");
        assert_eq!(nome_zip(v(3, 1, 0)), "isola-3.1.0-windows-x64.zip");
    }
}
