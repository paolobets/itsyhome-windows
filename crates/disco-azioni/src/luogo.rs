//! Le regole delle cartelle dove si può agire, in sola lettura: quelle di `disco::perimetro` più ciò che per leggere bastava
//! così, e per spostare o eliminare no. Le usano le azioni e, per provare una destinazione prima di salvarla, isola.
//!
//! `GetVolumeNameForVolumeMountPointW` (https://learn.microsoft.com/en-us/windows/win32/api/fileapi/…, letta il 30/12/2026):
//! il GUID del volume, con la barra finale nella domanda. Il numero di serie è quello di `sistema::identita`, «that the
//! operating system assigns when a hard disk is formatted» (nf-fileapi-getvolumeinformationw, letta il 31/12/2026).

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use disco::perimetro::{cartelle_di_sistema, componenti, risolto, Perimetro};
use disco::scorri::{nuvola_di, Attributi, AttributiVeri, OneDrive};
use disco::sistema;
use disco_protocollo::azioni::Motivo;
use disco_protocollo::{Nuvola, Richiesta};
use windows::Win32::Storage::FileSystem::GetVolumeNameForVolumeMountPointW;
use windows_core::HSTRING;

use crate::controlli::{filo, volume_del};

/// Una domanda su un percorso, o su un file aperto.
pub type Domanda<T, R> = Box<dyn Fn(&T) -> R>;

/// Ciò che delle cartelle si chiede al sistema: nelle prove è finto, o ristretto alla cartella temporanea.
pub struct Luoghi {
    /// Le cartelle dove non si tocca mai niente. Se non si sa quali sono, non si tocca niente da nessuna parte.
    pub sistema: Result<Vec<PathBuf>, Motivo>,
    pub fissa: fn(&Path) -> bool,
    pub risolvi: fn(&Path) -> io::Result<PathBuf>,
    pub esiste: Domanda<Path, io::Result<bool>>,
    pub file_system: fn(&Path) -> Option<String>,
    pub attributi: Box<dyn Attributi>,
    pub onedrive: fn() -> OneDrive,
    pub volume_di_lettera: fn(&Path) -> bool,
    /// Se un percorso diviso in componenti è dentro un Cestino.
    pub nel_cestino: fn(&[String]) -> bool,
}

impl Luoghi {
    pub fn veri() -> Self {
        Self::con(altre_appdata(profili(), sistema::percorso_risolto).map(|altre| cartelle_di_sistema().into_iter().chain(altre).collect()), Box::new(sistema::esiste))
    }

    /// Per le prove col processo vero: nessuna cartella di sistema, e fuori da `base` non si guarda niente.
    pub(crate) fn di_prova(base: PathBuf) -> Self {
        let esiste: Domanda<Path, io::Result<bool>> = Box::new(move |p| if p.starts_with(&base) { sistema::esiste(p) } else { Ok(base.starts_with(p)) });
        Self { onedrive: OneDrive::default, ..Self::con(Ok(vec![]), esiste) }
    }

    fn con(cartelle: Result<Vec<PathBuf>, Motivo>, esiste: Domanda<Path, io::Result<bool>>) -> Self {
        Self {
            sistema: cartelle,
            fissa: sistema::unita_fissa,
            risolvi: sistema::percorso_risolto,
            esiste,
            file_system: sistema::file_system,
            attributi: Box::new(AttributiVeri),
            onedrive: OneDrive::del_sistema,
            volume_di_lettera: sistema::volume_di_lettera,
            nel_cestino,
        }
    }
}

/// Se un percorso diviso in componenti è dentro il Cestino di un'unità.
pub fn nel_cestino(c: &[String]) -> bool {
    c.len() > 3 && c[1] == "$recycle.bin"
}

/// Chi è il volume di una cartella che c'è: il GUID e il numero di serie, insieme. `None` se non si sa, o se la cartella sta
/// su un disco montato dentro un altro.
pub fn volume(cartella: &Path) -> Option<String> {
    if !sistema::volume_di_lettera(cartella) {
        return None;
    }
    let serie = volume_del(&filo(cartella).ok()?)?;
    Some(format!("{} {serie:08X}", guid(cartella.ancestors().last()?)?))
}

/// Il GUID del volume di un'unità, con le graffe.
pub(crate) fn guid(unita: &Path) -> Option<String> {
    let mut nome = [0u16; 64];
    // SAFETY: il testo finisce con uno zero; `nome` porta con sé la sua misura.
    unsafe { GetVolumeNameForVolumeMountPointW(&HSTRING::from(unita), &mut nome) }.ok()?;
    let testo = String::from_utf16_lossy(&nome);
    let da = testo.find('{')?;
    let a = testo.find('}').filter(|a| *a > da)?;
    Some(testo[da..=a].to_owned())
}

/// Dove portano le `AppData` degli altri utenti, se sono state spostate altrove: lì il nome non le tradisce più. Di un
/// profilo che non si può leggere non si sa: resta il controllo di [`luogo_ammesso`]. Se non si sa quali sono i profili,
/// non si tocca niente.
pub(crate) fn altre_appdata(profili: io::Result<Vec<PathBuf>>, risolvi: impl Fn(&Path) -> io::Result<PathBuf>) -> Result<Vec<PathBuf>, Motivo> {
    let mut dove = Vec::new();
    for profilo in profili.map_err(|_| Motivo::FuoriPerimetro)? {
        let base = profilo.join("AppData");
        for cartella in [base.clone(), base.join("Local"), base.join("LocalLow"), base.join("Roaming")] {
            dove.extend(risolvi(&cartella).ok().and_then(risolto).map(|(p, _)| p));
        }
    }
    Ok(dove)
}

/// Le cartelle degli utenti di questo PC.
fn profili() -> io::Result<Vec<PathBuf>> {
    let mio = std::env::var_os("USERPROFILE").ok_or(io::ErrorKind::NotFound)?;
    fs::read_dir(Path::new(&mio).parent().ok_or(io::ErrorKind::NotFound)?)?.map(|voce| voce.map(|v| v.path())).collect()
}

/// Ciò che la richiesta permette, chiesto adesso.
pub fn perimetro(a: &Luoghi, r: &Richiesta) -> Result<Perimetro, Motivo> {
    Perimetro::nuovo(r, a.sistema.as_ref().map_err(|m| *m)?, a.fissa, a.risolvi, &*a.esiste, a.file_system).map_err(|_| Motivo::FuoriPerimetro)
}

/// Le cartelle dove leggere era un rischio accettato e agire no: un repository git, anche bare, in qualunque cartella
/// sopra; un disco montato in una cartella; la `AppData` di qualcuno, spostata e senza più il suo nome. Se non si può
/// sapere, no.
pub(crate) fn luogo_ammesso(a: &Luoghi, cartella: &Path) -> Result<(), Motivo> {
    let puo_esserci = |p: PathBuf| !matches!((a.esiste)(&p), Ok(false));
    let tutti = |c: &Path, nomi: [&str; 3]| nomi.into_iter().all(|n| puo_esserci(c.join(n)));
    let vietata = |c: &Path| puo_esserci(c.join(".git")) || tutti(c, ["HEAD", "objects", "refs"]) || tutti(c, ["Local", "LocalLow", "Roaming"]);
    if !(a.volume_di_lettera)(cartella) || cartella.ancestors().any(vietata) {
        return Err(Motivo::FuoriPerimetro);
    }
    Ok(())
}

/// Se i file della cartella stanno nel cloud, chiesto adesso.
pub fn nuvola(a: &Luoghi, p: &Perimetro, cartella: &Path) -> Nuvola {
    nuvola_di(p, &(a.onedrive)(), &*a.attributi, cartella)
}

/// Una cartella dove si può mettere un file.
pub struct Arrivo {
    /// La più profonda che c'è già.
    pub esistente: PathBuf,
    /// Quelle da creare, dalla più esterna.
    pub mancano: Vec<PathBuf>,
}

/// Controlla una cartella d'arrivo coi divieti di una radice, più il cloud. Della richiesta contano le escluse e le
/// cartelle nel cloud. Non crea niente.
pub fn arrivo(a: &Luoghi, r: &Richiesta, dove: &Path) -> Result<Arrivo, Motivo> {
    let fuori = Motivo::FuoriPerimetro;
    let scritta = componenti(dove).ok_or(fuori)?;
    // Una `.git` nuova farebbe un repository di ciò che le sta intorno.
    if scritta.iter().any(|n| n == ".git") {
        return Err(fuori);
    }
    // Prima l'unità: cercare una cartella in rete sveglierebbe chi sta in rete.
    if (a.nel_cestino)(&scritta) || !(a.fissa)(dove.ancestors().last().ok_or(fuori)?) {
        return Err(fuori);
    }
    let mut mancano = Vec::new();
    let mut esistente = None;
    for c in dove.ancestors() {
        match (a.esiste)(c) {
            Ok(true) => {
                esistente = Some(c);
                break;
            }
            Ok(false) => mancano.push(c.to_path_buf()),
            Err(_) => return Err(Motivo::NonRiuscito),
        }
    }
    mancano.reverse();
    let esistente = esistente.ok_or(fuori)?;
    let testo = esistente.to_str().ok_or(fuori)?.to_owned();
    let p = perimetro(a, &Richiesta { radici: vec![testo], scaricati: Vec::new(), ..r.clone() })?;
    // Scritta per dove porta davvero, e niente di ciò che manca vietato per nome.
    let vera = p.radici().first().and_then(|v| componenti(v));
    if vera != componenti(esistente) || !p.cartella_ammessa(dove) {
        return Err(fuori);
    }
    luogo_ammesso(a, esistente)?;
    if nuvola(a, &p, esistente) != Nuvola::No {
        return Err(Motivo::NelCloud);
    }
    Ok(Arrivo { esistente: esistente.to_path_buf(), mancano })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn volume_di_una_cartella() {
        let t = tempfile::tempdir().unwrap();
        let base = risolto(sistema::percorso_risolto(t.path()).unwrap()).unwrap().0;
        fs::create_dir(base.join("sotto")).unwrap();
        let uno = volume(&base).unwrap();
        assert!(uno.starts_with('{') && uno.contains("} "), "GUID e numero di serie");
        assert_eq!(volume(&base.join("sotto")), Some(uno));
        assert_eq!(volume(&base.join("manca")), None);
    }
}
