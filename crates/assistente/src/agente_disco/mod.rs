//! L'agente disco visto da isola (I2): configurazione, regole e registro, senza interfaccia. Solo Windows.
//!
//! - [`config`]: `disco.json`, la copia confermata, e che cosa va bene come destinazione;
//! - [`proposte`]: che cosa suggerire, e le risposte già date;
//! - [`registro`]: ogni azione sui file, da prima che cominci;
//! - [`processi`]: avviare il motore e parlarci, un processo per volta;
//! - [`azioni`]: ordinare un'azione e scriverla nel registro mentre avviene;
//! - [`quando`]: quando parte un giro, e quando si sospende.
//!
//! Qui non si sposta e non si elimina nessun file dell'utente: lo fa solo `disco-azioni`, in un altro processo. Lo controlla
//! `fuori_da_disco_azioni_nessuna_eliminazione`, in `disco`. I percorsi stanno nei file della cartella dati e nelle frasi
//! per la persona, mai in `Debug`, negli errori o nei registri di diagnosi.
//!
//! Pagine ufficiali, lette il 31/12/2026 (https://learn.microsoft.com/en-us/windows/win32/api/shlobj_core/…):
//! - `SHGetKnownFolderPath` (nf-shlobj_core-shgetknownfolderpath): il percorso, senza barra finale, va liberato con
//!   `CoTaskMemFree`.
//! - `KF_FLAG_DONT_VERIFY` (ne-shlobj_core-known_folder_flag): non controlla che la cartella ci sia, cosa che su una
//!   cartella in rete «might take longer». Se c'è lo guardiamo noi, e solo sui dischi del PC.

pub mod azioni;
pub mod config;
pub mod processi;
pub mod proposte;
pub mod quando;
pub mod registro;

use std::cell::OnceCell;
use std::path::{Path, PathBuf};

use disco::perimetro::{risolto, Perimetro};
use disco_azioni::luogo::{self, Luoghi};
use disco_protocollo::{Nuvola, Richiesta, MINIMO_BYTE, ORE_RECENTE};

use crate::avvio;

/// Le cartelle che Windows conosce per nome, ovunque siano.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CartellaNota {
    Download,
    Desktop,
    Documenti,
    Immagini,
    Video,
    /// Quella dell'utente, che le contiene quasi sempre.
    Utente,
}

/// Ciò che si chiede a Windows sulle cartelle: nelle prove è finto, e non esce dalla cartella temporanea.
pub trait Sistema {
    /// Le domande delle regole comuni, quelle di `disco` e `disco-azioni`.
    fn luoghi(&self) -> &Luoghi;
    /// Se l'unità è in rete, senza cercarla.
    fn di_rete(&self, unita: &Path) -> bool;
    /// Chi è il volume della cartella: GUID e numero di serie. `None` = non si sa.
    fn volume(&self, cartella: &Path) -> Option<String>;
    fn nota(&self, quale: CartellaNota) -> Option<PathBuf>;
}

/// Quello vero. Finché non serve non chiede niente.
#[derive(Default)]
pub struct SistemaVero(OnceCell<Luoghi>);

impl Sistema for SistemaVero {
    fn luoghi(&self) -> &Luoghi {
        self.0.get_or_init(Luoghi::veri)
    }

    fn di_rete(&self, unita: &Path) -> bool {
        disco::sistema::unita_di_rete(unita)
    }

    fn volume(&self, cartella: &Path) -> Option<String> {
        luogo::volume(cartella)
    }

    fn nota(&self, quale: CartellaNota) -> Option<PathBuf> {
        use windows::Win32::System::Com::CoTaskMemFree;
        use windows::Win32::UI::Shell::{
            FOLDERID_Desktop, FOLDERID_Documents, FOLDERID_Downloads, FOLDERID_Pictures, FOLDERID_Profile, FOLDERID_Videos, SHGetKnownFolderPath,
            KF_FLAG_DONT_VERIFY,
        };
        let id = match quale {
            CartellaNota::Download => FOLDERID_Downloads,
            CartellaNota::Desktop => FOLDERID_Desktop,
            CartellaNota::Documenti => FOLDERID_Documents,
            CartellaNota::Immagini => FOLDERID_Pictures,
            CartellaNota::Video => FOLDERID_Videos,
            CartellaNota::Utente => FOLDERID_Profile,
        };
        // SAFETY: `id` vive per tutta la chiamata. Il testo dato da Windows finisce con uno zero: si copia e poi si libera, una
        // volta sola.
        unsafe {
            let testo = SHGetKnownFolderPath(&id, KF_FLAG_DONT_VERIFY, None).ok()?;
            let copia = testo.to_hstring();
            CoTaskMemFree(Some(testo.0 as _));
            Some(PathBuf::from(copia.to_os_string()))
        }
    }
}

/// Perché la cartella dei dati non si può usare. Senza, l'agente disco non parte.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErroreDati {
    /// Non c'è e non si riesce a crearla.
    NonSiCrea,
    /// È in rete, su un disco che non va bene, o non si sa dove porta.
    NonAmmessa,
    /// Sta in una cartella sincronizzata, o non si sa: i nomi dei file finirebbero nel cloud.
    NelCloud,
}

/// La cartella dei dati dell'agente disco: configurazione, registro e indice del motore. La danno a tutti solo questa
/// funzione e [`cartella_dati_da`]: creata, scritta per dove porta davvero, come la vuole il motore, e fuori dal cloud.
pub fn cartella_dati(s: &dyn Sistema) -> Result<PathBuf, ErroreDati> {
    cartella_dati_da(&avvio::cartella_locale(std::env::var_os(avvio::VAR_CARTELLA)), s)
}

fn cartella_dati_da(base: &Path, s: &dyn Sistema) -> Result<PathBuf, ErroreDati> {
    let l = s.luoghi();
    // Prima l'unità: creare una cartella in rete sveglierebbe chi sta in rete.
    if !base.is_absolute() || !base.ancestors().last().is_some_and(l.fissa) {
        return Err(ErroreDati::NonAmmessa);
    }
    // Poi la cartella più interna che c'è già: se è nel cloud, non ci si lascia nemmeno una cartella vuota.
    let gia_li = base.ancestors().find(|p| !matches!((l.esiste)(p), Ok(false))).ok_or(ErroreDati::NonAmmessa)?;
    if !gia_li.is_dir() {
        return Err(ErroreDati::NonSiCrea);
    }
    va_bene(gia_li, l)?;
    std::fs::create_dir_all(base).map_err(|_| ErroreDati::NonSiCrea)?;
    va_bene(base, l)
}

/// Dove porta davvero una cartella che c'è, se ci possono stare i dati.
fn va_bene(cartella: &Path, l: &Luoghi) -> Result<PathBuf, ErroreDati> {
    let (vera, _) = (l.risolvi)(cartella).ok().and_then(risolto).ok_or(ErroreDati::NonAmmessa)?;
    let testo = vera.to_str().ok_or(ErroreDati::NonAmmessa)?.to_owned();
    // Le regole di una radice, senza quelle che qui non valgono: il suo posto è dentro `AppData`, e un `.git` sopra non conta.
    let p = Perimetro::nuovo(&richiesta(vec![testo]), &[], l.fissa, l.risolvi, |_| Ok(false), l.file_system).map_err(|_| ErroreDati::NonAmmessa)?;
    match luogo::nuvola(l, &p, &vera) {
        Nuvola::No => Ok(vera),
        Nuvola::Si | Nuvola::NonSiSa => Err(ErroreDati::NelCloud),
    }
}

/// Una richiesta con le sole cartelle da guardare, e il resto di serie: serve a chiedere alle regole comuni.
fn richiesta(radici: Vec<String>) -> Richiesta {
    Richiesta {
        radici,
        escluse: Vec::new(),
        dati: String::new(),
        minimo_byte: MINIMO_BYTE,
        cloud: Vec::new(),
        parole_versione: Vec::new(),
        ore_recente: ORE_RECENTE,
        scaricati: Vec::new(),
    }
}

#[cfg(test)]
pub mod prove {
    //! Una cartella temporanea e un sistema finto che non vede altro.

    use super::*;
    use disco::scorri::{Attributi, AttributiVeri, OneDrive};
    use disco::sistema::{self, Reparse};
    use std::cell::RefCell;
    use std::collections::HashMap;
    use std::fs;
    use std::io;

    fn ha(p: &Path, nome: &str) -> bool {
        p.iter().any(|c| c == nome)
    }

    /// Una cartella `cloud-finto` è sincronizzata, di `chissa` non si sa.
    struct PerNome;

    impl Attributi for PerNome {
        fn attributi(&self, m: &fs::Metadata) -> u32 {
            AttributiVeri.attributi(m)
        }
        fn reparse(&self, p: &Path) -> io::Result<Reparse> {
            AttributiVeri.reparse(p)
        }
        fn sincronizzata(&self, cartella: &Path) -> io::Result<bool> {
            if ha(cartella, "chissa") { Err(io::ErrorKind::Other.into()) } else { Ok(ha(cartella, "cloud-finto")) }
        }
    }

    /// `R:` è in rete, `E:` una chiavetta: non si cercano mai. `sistema-finto` è di Windows, `fat` ha un altro file system,
    /// `montato` è un altro disco.
    pub struct Banco {
        _t: Option<tempfile::TempDir>,
        pub base: PathBuf,
        luoghi: Luoghi,
        pub volume: RefCell<String>,
        pub note: HashMap<&'static str, PathBuf>,
    }

    impl Banco {
        pub fn nuovo() -> Self {
            let t = tempfile::tempdir().unwrap();
            let base = risolto(sistema::percorso_risolto(t.path()).unwrap()).unwrap().0;
            Self { _t: Some(t), ..Self::su(base) }
        }

        /// Un altro sulla cartella di uno che c'è già.
        pub fn su(base: PathBuf) -> Self {
            let dentro = base.clone();
            let luoghi = Luoghi {
                sistema: Ok(vec![base.join("sistema-finto")]),
                fissa: |p| !p.starts_with(r"R:\") && !p.starts_with(r"E:\") && sistema::unita_fissa(p),
                risolvi: |p| {
                    assert!(!p.starts_with(r"R:\") && !p.starts_with(r"E:\") && !p.starts_with(r"\\server"), "non si cerca");
                    sistema::percorso_risolto(p)
                },
                esiste: Box::new(move |p| if p.starts_with(&dentro) { sistema::esiste(p) } else { Ok(dentro.starts_with(p)) }),
                file_system: |p| Some(if ha(p, "fat") { "FAT32" } else { "NTFS" }.into()),
                attributi: Box::new(PerNome),
                onedrive: OneDrive::default,
                volume_di_lettera: |p| !ha(p, "montato"),
                nel_cestino: |c| c.iter().any(|n| n == "cestino-finto"),
            };
            Self { _t: None, base, luoghi, volume: RefCell::new("{guid-inventato} 0000ABCD".into()), note: HashMap::new() }
        }

        /// Crea la cartella e ne dà il percorso.
        pub fn cartella(&self, nome: &str) -> String {
            let p = self.percorso(nome);
            fs::create_dir_all(&p).unwrap();
            p
        }

        pub fn percorso(&self, nome: &str) -> String {
            self.base.join(nome.replace('/', "\\")).to_str().unwrap().to_owned()
        }

        /// La cartella dei dati delle prove.
        pub fn dati(&self) -> PathBuf {
            self.cartella("dati").into()
        }
    }

    impl Sistema for Banco {
        fn luoghi(&self) -> &Luoghi {
            &self.luoghi
        }
        fn di_rete(&self, unita: &Path) -> bool {
            unita == Path::new(r"R:\")
        }
        fn volume(&self, cartella: &Path) -> Option<String> {
            (!ha(cartella, "montato")).then(|| self.volume.borrow().clone())
        }
        fn nota(&self, quale: CartellaNota) -> Option<PathBuf> {
            self.note.get(format!("{quale:?}").as_str()).cloned()
        }
    }

    pub fn giunzione(da: &str, a: &str) {
        let esito = std::process::Command::new("cmd").args(["/d", "/c", "mklink", "/J", da, a]).output().unwrap();
        assert!(esito.status.success());
    }

    pub fn nomi(cartella: &Path) -> Vec<String> {
        let mut nomi: Vec<_> = fs::read_dir(cartella).unwrap().map(|v| v.unwrap().file_name().into_string().unwrap()).collect();
        nomi.sort();
        nomi
    }
}

#[cfg(test)]
mod tests {
    use super::prove::{giunzione, Banco};
    use super::*;

    #[test]
    fn dati_creata_e_risolta() {
        let b = Banco::nuovo();
        let nuova = b.percorso("nuova/dati");
        assert_eq!(cartella_dati_da(Path::new(&nuova), &b), Ok(PathBuf::from(&nuova)));
        assert!(Path::new(&nuova).is_dir());
        // Scritta in un altro modo, o per un'altra strada, è sempre lei.
        giunzione(&b.percorso("strada"), &b.percorso("nuova"));
        for scritta in [b.percorso("strada/dati"), nuova.to_uppercase(), nuova.replace('\\', "/"), format!("{nuova}\\")] {
            assert_eq!(cartella_dati_da(Path::new(&scritta), &b), Ok(PathBuf::from(&nuova)), "{scritta}");
        }
    }

    #[test]
    fn dati_mai_nel_cloud_ne_in_rete() {
        let b = Banco::nuovo();
        for c in ["cloud-finto", "chissa", "fat"] {
            b.cartella(c);
        }
        giunzione(&b.percorso("strada"), &b.percorso("cloud-finto"));
        for (dove, errore) in [
            (b.percorso("cloud-finto/dati"), ErroreDati::NelCloud),
            (b.percorso("strada/dati"), ErroreDati::NelCloud),
            (b.percorso("chissa/dati"), ErroreDati::NelCloud),
            (b.percorso("fat/dati"), ErroreDati::NonAmmessa),
            (r"R:\dati".into(), ErroreDati::NonAmmessa),
            (r"\\server\dati".into(), ErroreDati::NonAmmessa),
            ("dati".into(), ErroreDati::NonAmmessa),
        ] {
            // Quelle in rete non si cercano nemmeno qui.
            let c_e = || Path::new(&dove).starts_with(&b.base) && Path::new(&dove).exists();
            let c_era = c_e();
            assert_eq!(cartella_dati_da(Path::new(&dove), &b), Err(errore), "{dove}");
            assert_eq!(c_e(), c_era, "se si rifiuta non si crea: {dove}");
        }
        std::fs::write(b.percorso("file"), "x").unwrap();
        assert_eq!(cartella_dati_da(Path::new(&b.percorso("file")), &b), Err(ErroreDati::NonSiCrea));
    }
}
