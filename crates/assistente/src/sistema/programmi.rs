//! I programmi installati, come si dichiarano a Windows: nome e versione, in sola lettura. Servono all'agente disco per
//! riconoscere gli installer che non servono più.
//!
//! Pagine ufficiali, lette il 31/12/2026 (https://learn.microsoft.com/en-us/windows/win32/…):
//! - `Uninstall` (msi/uninstall-registry-key): una sottochiave per programma, con `DisplayName` e `DisplayVersion`.
//! - `KEY_WOW64_64KEY` e `KEY_WOW64_32KEY` (winprog64/accessing-an-alternate-registry-view): le due viste di
//!   `HKEY_LOCAL_MACHINE\Software`, qualunque sia il processo che chiede. Le sottochiavi si aprono con lo stesso valore.
//! - Chiavi condivise (winprog64/shared-registry-keys): `HKEY_CURRENT_USER\Software` ha una vista sola. Che i programmi di un
//!   solo utente si scrivano lì sotto non è in queste pagine: è l'uso, e se non c'è niente si salta.

use std::collections::BTreeSet;
use std::io;

use windows_registry::{CURRENT_USER, LOCAL_MACHINE};

use crate::agente_disco::proposte::Programma;

const CHIAVE: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall";
const VISTA_64: u32 = 0x0100;
const VISTA_32: u32 = 0x0200;

/// Dove si scrive un programma quando si installa.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dove {
    /// Per tutti, a 64 bit.
    Tutti64,
    /// Per tutti, a 32 bit.
    Tutti32,
    /// Solo per chi usa il PC adesso.
    Utente,
}

/// Nome e versione di una voce, se ci sono.
pub type Voce = (Option<String>, Option<String>);

/// Chi legge l'elenco: nelle prove è finto.
pub trait Elenco {
    fn voci(&self, dove: Dove) -> io::Result<Vec<Voce>>;
}

/// Il registro di Windows.
pub struct ElencoVero;

impl Elenco for ElencoVero {
    fn voci(&self, dove: Dove) -> io::Result<Vec<Voce>> {
        let (radice, vista) = match dove {
            Dove::Tutti64 => (LOCAL_MACHINE, VISTA_64),
            Dove::Tutti32 => (LOCAL_MACHINE, VISTA_32),
            Dove::Utente => (CURRENT_USER, 0),
        };
        let chiave = radice.options().read().access(vista).open(CHIAVE).map_err(io::Error::from)?;
        let voce = |nome: String| {
            let v = chiave.options().read().access(vista).open(nome).ok()?;
            Some((v.get_string("DisplayName").ok(), v.get_string("DisplayVersion").ok()))
        };
        Ok(chiave.keys().map_err(io::Error::from)?.filter_map(voce).collect())
    }
}

/// I programmi che dicono nome e versione, ognuno una volta. Dove non si può leggere si salta: al più si propone di meno.
pub fn installati(elenco: &dyn Elenco) -> Vec<Programma> {
    let mut tutti = BTreeSet::new();
    for dove in [Dove::Tutti64, Dove::Tutti32, Dove::Utente] {
        for voce in elenco.voci(dove).unwrap_or_default() {
            let (Some(nome), Some(versione)) = voce else { continue };
            if !nome.trim().is_empty() && !versione.trim().is_empty() {
                tutti.insert(Programma { nome, versione });
            }
        }
    }
    tutti.into_iter().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Finto;

    impl Elenco for Finto {
        fn voci(&self, dove: Dove) -> io::Result<Vec<Voce>> {
            let voce = |nome: &str, versione: &str| (Some(nome.to_owned()), Some(versione.to_owned()));
            match dove {
                Dove::Tutti64 => Ok(vec![voce("Attrezzo", "2"), (Some("Senza versione".into()), None), (None, Some("1".into())), (None, None)]),
                Dove::Tutti32 => Err(io::ErrorKind::PermissionDenied.into()),
                Dove::Utente => Ok(vec![voce("Attrezzo", "2"), voce("Attrezzo", "1"), voce("Mio", "0.1"), voce(" ", "1"), voce("Vuota", " ")]),
            }
        }
    }

    #[test]
    fn da_tutti_i_posti_una_volta_sola() {
        let letti: Vec<_> = installati(&Finto).into_iter().map(|p| (p.nome, p.versione)).collect();
        let attesi = [("Attrezzo", "1"), ("Attrezzo", "2"), ("Mio", "0.1")].map(|(n, v)| (n.to_owned(), v.to_owned()));
        assert_eq!(letti, attesi);
    }

    /// Il registro vero, in sola lettura: solo su GitHub Actions, mai sul PC di chi sviluppa.
    #[test]
    fn elenco_vero() {
        use std::io::Write;
        let gira = std::env::var_os("CI").is_some();
        let che_cosa = if gira { "GIRA" } else { "SALTATO: gira solo su GitHub Actions (legge i programmi installati)" };
        let _ = io::stderr().write_all(format!("\n{che_cosa}: elenco_vero\n").as_bytes());
        if !gira {
            return;
        }
        for dove in [Dove::Tutti64, Dove::Tutti32] {
            let voci = ElencoVero.voci(dove).unwrap_or_else(|e| panic!("{dove:?}: {:?}", e.kind()));
            assert!(voci.iter().any(|(nome, versione)| nome.is_some() && versione.is_some()), "{dove:?}: nessun programma");
        }
        assert!(!installati(&ElencoVero).is_empty());
    }
}
