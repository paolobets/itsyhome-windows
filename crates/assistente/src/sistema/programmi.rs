//! I programmi installati, come si dichiarano a Windows: nome e versione, in sola lettura. Servono all'agente disco per
//! riconoscere gli installer che non servono più.
//!
//! Pagine ufficiali, lette il 31/12/2026 (https://learn.microsoft.com/en-us/windows/win32/…):
//! - `Uninstall` (msi/uninstall-registry-key): una sottochiave per programma, con `DisplayName` e `DisplayVersion`.
//! - `KEY_WOW64_64KEY` e `KEY_WOW64_32KEY` (winprog64/accessing-an-alternate-registry-view): le due viste di
//!   `HKEY_LOCAL_MACHINE\Software`, qualunque sia il processo che chiede. Le sottochiavi si aprono con lo stesso valore.
//! - `RegEnumKeyExW` e `RegQueryInfoKeyW` (api/winreg/…): l'elenco delle sottochiavi, quante sono e quando la
//!   chiave è stata scritta. Che la data cambi anche aggiungendo o togliendo una sottochiave lì non è detto: il numero basta quasi
//!   sempre, la data serve se una va e un'altra viene.
//! - Limiti (sysinfo/registry-element-size-limits): il nome di una chiave ha al più 255 caratteri.
//! - Chiavi condivise (winprog64/shared-registry-keys): `HKEY_CURRENT_USER\Software` ha una vista sola. Che i programmi di un
//!   solo utente si scrivano lì sotto non è in queste pagine: è l'uso, e se non c'è niente si salta.

use std::collections::BTreeSet;
use std::io;
use std::ptr::{null, null_mut};

use windows_registry::{Key, CURRENT_USER, LOCAL_MACHINE};
use windows_sys::Win32::Foundation::{ERROR_NO_MORE_ITEMS, FILETIME};
use windows_sys::Win32::System::Registry::{RegEnumKeyExW, RegQueryInfoKeyW, HKEY};

use crate::agente_disco::proposte::Programma;

const CHIAVE: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall";
const VISTA_64: u32 = 0x0100;
const VISTA_32: u32 = 0x0200;
/// `ERROR_MORE_DATA`, come `HRESULT`: un valore è cresciuto fra quando se n'è chiesta la lunghezza e quando si è letto.
const CRESCIUTO: u32 = 0x8007_00EA;
/// Quante volte si ricomincia, se intanto l'elenco cambia.
const RIPRESE: u32 = 3;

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

/// Chi apre gli elenchi: nelle prove è finto.
pub trait Elenco {
    fn apri(&self, dove: Dove) -> io::Result<Box<dyn Aperto>>;
}

/// Un elenco aperto. Un errore vuol dire che intanto è cambiato, o che non si sa.
pub trait Aperto {
    /// Quante voci ci sono e quando è cambiato: se è uguale prima e dopo, intanto nessuno ne ha aggiunte né tolte.
    fn stato(&self) -> io::Result<(u32, u64)>;
    /// Il nome della voce a quel posto; `None` dopo l'ultima.
    fn nome(&self, posto: u32) -> io::Result<Option<String>>;
    /// Una voce che non si può aprire è vuota.
    fn voce(&self, nome: &str) -> io::Result<Voce>;
}

/// Il registro di Windows.
pub struct ElencoVero;

struct ApertoVero {
    chiave: Key,
    vista: u32,
}

impl Elenco for ElencoVero {
    fn apri(&self, dove: Dove) -> io::Result<Box<dyn Aperto>> {
        let (radice, vista) = match dove {
            Dove::Tutti64 => (LOCAL_MACHINE, VISTA_64),
            Dove::Tutti32 => (LOCAL_MACHINE, VISTA_32),
            Dove::Utente => (CURRENT_USER, 0),
        };
        let chiave = radice.options().read().access(vista).open(CHIAVE).map_err(io::Error::from)?;
        Ok(Box::new(ApertoVero { chiave, vista }))
    }
}

/// `Key::keys` non va bene: prende la lunghezza dei nomi una volta sola, e se intanto ne arriva uno più lungo si ferma lì senza
/// dirlo, o va in panico in debug.
impl Aperto for ApertoVero {
    fn stato(&self) -> io::Result<(u32, u64)> {
        let mut quante = 0;
        let mut quando = FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
        // SAFETY: la chiave è aperta finché c'è `self`; i due puntatori non nulli sono a variabili locali.
        let esito = unsafe {
            RegQueryInfoKeyW(
                self.chiave.as_raw() as HKEY,
                null_mut(),
                null_mut(),
                null(),
                &mut quante,
                null_mut(),
                null_mut(),
                null_mut(),
                null_mut(),
                null_mut(),
                null_mut(),
                &mut quando,
            )
        };
        if esito != 0 {
            return Err(io::Error::from_raw_os_error(esito as i32));
        }
        Ok((quante, u64::from(quando.dwHighDateTime) << 32 | u64::from(quando.dwLowDateTime)))
    }

    fn nome(&self, posto: u32) -> io::Result<Option<String>> {
        // Il nome di una chiave ha al più 255 caratteri, più lo zero.
        let mut nome = [0u16; 256];
        let mut lungo = nome.len() as u32;
        // SAFETY: la chiave è aperta finché c'è `self`; `lungo` è la capienza di `nome`, zero finale compreso.
        let esito = unsafe { RegEnumKeyExW(self.chiave.as_raw() as HKEY, posto, nome.as_mut_ptr(), &mut lungo, null(), null_mut(), null_mut(), null_mut()) };
        match esito {
            0 => Ok(Some(String::from_utf16_lossy(nome.get(..lungo as usize).unwrap_or_default()))),
            ERROR_NO_MORE_ITEMS => Ok(None),
            e => Err(io::Error::from_raw_os_error(e as i32)),
        }
    }

    fn voce(&self, nome: &str) -> io::Result<Voce> {
        // Se intanto è stata tolta lo dice lo stato.
        let Ok(voce) = self.chiave.options().read().access(self.vista).open(nome) else { return Ok((None, None)) };
        let testo = |valore: &str| match voce.get_string(valore) {
            Ok(testo) => Ok(Some(testo)),
            Err(e) if e.code().0 as u32 == CRESCIUTO => Err(io::Error::from(e)),
            Err(_) => Ok(None),
        };
        Ok((testo("DisplayName")?, testo("DisplayVersion")?))
    }
}

/// I programmi che dicono nome e versione, ognuno una volta. Dove non si può aprire si salta: al più si propone di meno. `None`
/// se un elenco continua a cambiare mentre si legge: non si sa, e non va proposto nessun installer.
pub fn installati(elenco: &dyn Elenco) -> Option<Vec<Programma>> {
    let mut tutti = BTreeSet::new();
    for dove in [Dove::Tutti64, Dove::Tutti32, Dove::Utente] {
        for voce in voci(elenco, dove)? {
            let (Some(nome), Some(versione)) = voce else { continue };
            if !nome.trim().is_empty() && !versione.trim().is_empty() {
                tutti.insert(Programma { nome, versione });
            }
        }
    }
    Some(tutti.into_iter().collect())
}

fn voci(elenco: &dyn Elenco, dove: Dove) -> Option<Vec<Voce>> {
    for ripresa in 0..=RIPRESE {
        // Si riapre ogni volta: una chiave tolta e rifatta non è più quella di prima.
        let Ok(aperto) = elenco.apri(dove) else { return (ripresa == 0).then(Vec::new) };
        if let Ok(Some(voci)) = una_lettura(&*aperto) {
            return Some(voci);
        }
    }
    None
}

/// `None` se intanto è cambiato.
fn una_lettura(aperto: &dyn Aperto) -> io::Result<Option<Vec<Voce>>> {
    let prima = aperto.stato()?;
    let mut voci = Vec::new();
    for posto in 0.. {
        let Some(nome) = aperto.nome(posto)? else { break };
        voci.push(aperto.voce(&nome)?);
    }
    Ok((aperto.stato()? == prima).then_some(voci))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::rc::Rc;

    fn voce(nome: &str, versione: &str) -> Voce {
        (Some(nome.to_owned()), Some(versione.to_owned()))
    }

    fn coppie(p: Option<Vec<Programma>>) -> Option<Vec<(String, String)>> {
        p.map(|p| p.into_iter().map(|p| (p.nome, p.versione)).collect())
    }

    /// Un elenco che non cambia: il nome di una voce è il suo posto.
    struct Fermo(Vec<Voce>);

    impl Aperto for Fermo {
        fn stato(&self) -> io::Result<(u32, u64)> {
            Ok((self.0.len() as u32, 1))
        }
        fn nome(&self, posto: u32) -> io::Result<Option<String>> {
            Ok(self.0.get(posto as usize).map(|_| posto.to_string()))
        }
        fn voce(&self, nome: &str) -> io::Result<Voce> {
            Ok(self.0[nome.parse::<usize>().unwrap()].clone())
        }
    }

    struct Finto;

    impl Elenco for Finto {
        fn apri(&self, dove: Dove) -> io::Result<Box<dyn Aperto>> {
            Ok(Box::new(Fermo(match dove {
                Dove::Tutti64 => vec![voce("Attrezzo", "2"), (Some("Senza versione".into()), None), (None, Some("1".into())), (None, None)],
                Dove::Tutti32 => return Err(io::ErrorKind::PermissionDenied.into()),
                Dove::Utente => vec![voce("Attrezzo", "2"), voce("Attrezzo", "1"), voce("Mio", "0.1"), voce(" ", "1"), voce("Vuota", " ")],
            })))
        }
    }

    #[test]
    fn da_tutti_i_posti_una_volta_sola() {
        let attesi = [("Attrezzo", "1"), ("Attrezzo", "2"), ("Mio", "0.1")].map(|(n, v)| (n.to_owned(), v.to_owned()));
        assert_eq!(coppie(installati(&Finto)), Some(attesi.into()));
    }

    #[derive(Clone, Copy, PartialEq)]
    enum Guaio {
        /// Fra il primo stato e il secondo arriva una voce.
        Arriva,
        /// Il nome non si legge: intanto è cresciuto.
        Nome,
        /// Un valore è cresciuto.
        Valore,
        /// La chiave non c'è più.
        Tolta,
    }

    /// Un elenco che cambia mentre si legge, le prime `volte` che si apre. Poi ha una voce in più.
    struct Mosso {
        guaio: Guaio,
        volte: u32,
        aperture: Cell<u32>,
        /// Se alla ripresa non si apre più.
        sparisce: bool,
    }

    struct ApertoMosso(Option<Guaio>, Rc<Cell<u32>>);

    impl Aperto for ApertoMosso {
        fn stato(&self) -> io::Result<(u32, u64)> {
            self.1.set(self.1.get() + 1);
            match self.0 {
                Some(Guaio::Arriva) => Ok((1, u64::from(self.1.get()))),
                Some(Guaio::Tolta) => Err(io::ErrorKind::NotFound.into()),
                _ => Ok((1, 1)),
            }
        }
        fn nome(&self, posto: u32) -> io::Result<Option<String>> {
            if self.0 == Some(Guaio::Nome) && posto == 1 {
                return Err(io::ErrorKind::Other.into());
            }
            Ok((posto < if self.0.is_some() { 1 } else { 2 }).then(|| format!("P{posto}")))
        }
        fn voce(&self, nome: &str) -> io::Result<Voce> {
            if self.0 == Some(Guaio::Valore) {
                return Err(io::ErrorKind::Other.into());
            }
            Ok(voce(nome, "1"))
        }
    }

    impl Elenco for Mosso {
        fn apri(&self, dove: Dove) -> io::Result<Box<dyn Aperto>> {
            if dove != Dove::Tutti64 {
                return Err(io::ErrorKind::NotFound.into());
            }
            let n = self.aperture.get() + 1;
            self.aperture.set(n);
            if self.sparisce && n > 1 {
                return Err(io::ErrorKind::NotFound.into());
            }
            Ok(Box::new(ApertoMosso((n <= self.volte).then_some(self.guaio), Rc::default())))
        }
    }

    /// Un elenco a metà non si usa mai: si ricomincia tre volte, poi non si sa.
    #[test]
    fn cambia_mentre_si_legge() {
        let due = || Some(vec![("P0".to_owned(), "1".to_owned()), ("P1".to_owned(), "1".to_owned())]);
        for guaio in [Guaio::Arriva, Guaio::Nome, Guaio::Valore, Guaio::Tolta] {
            for (volte, attesi, aperture) in [(0, due(), 1), (1, due(), 2), (3, due(), 4), (4, None, 4), (u32::MAX, None, 4)] {
                let m = Mosso { guaio, volte, aperture: Cell::new(0), sparisce: false };
                assert_eq!((coppie(installati(&m)), m.aperture.get()), (attesi, aperture), "{volte}");
            }
            let m = Mosso { guaio, volte: 1, aperture: Cell::new(0), sparisce: true };
            assert!(installati(&m).is_none());
        }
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
            let voci = voci(&ElencoVero, dove).unwrap_or_else(|| panic!("{dove:?}: non si sa"));
            assert!(voci.iter().any(|(nome, versione)| nome.is_some() && versione.is_some()), "{dove:?}: nessun programma");
        }
        assert!(installati(&ElencoVero).is_some_and(|p| !p.is_empty()));
    }
}
