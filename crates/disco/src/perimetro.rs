//! Quali cartelle il motore può leggere: è l'unico posto che lo decide.
//!
//! Una radice si confronta due volte, com'è scritta e per dove porta davvero (`subst`, nomi corti 8.3,
//! giunzioni), e da lì in poi si usa solo la forma risolta. Nel dubbio si rifiuta tutta la richiesta:
//! mai leggere di più in silenzio.
//!
//! Le forme che Windows interpreta a modo suo si rifiutano e non si normalizzano: «Naming Files, Paths,
//! and Namespaces» (https://learn.microsoft.com/en-us/windows/win32/fileio/naming-a-file, letta il
//! 30/12/2026) elenca i caratteri vietati, i nomi dei dispositivi e i prefissi `\\?\` e `\\.\`, e dice
//! di non finire un nome con uno spazio o un punto.

use std::fmt;
use std::io;
use std::path::{Path, PathBuf};

use disco_protocollo::{Codice, Quale, Richiesta};

/// Un percorso diviso in componenti, in minuscolo, unità compresa.
pub(crate) type Componenti = Vec<String>;

/// I soli file system da cui si legge: un'unità cloud in streaming si dichiara un disco fisso, ma FAT32 o con un nome
/// suo, e leggerla scaricherebbe tutto.
const FILE_SYSTEM: [&str; 2] = ["NTFS", "ReFS"];

/// Perché la richiesta non va bene.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rifiuto {
    pub codice: Codice,
    /// La cartella che non va, se è una sola.
    pub quale: Option<Quale>,
}

impl From<Codice> for Rifiuto {
    fn from(codice: Codice) -> Self {
        Self { codice, quale: None }
    }
}

/// Le cartelle che si possono leggere. `Debug` mostra solo quante sono.
pub struct Perimetro {
    radici: Vec<PathBuf>,
    ammesse: Vec<Componenti>,
    vietate: Vec<Vietata>,
    /// Le cartelle del cloud segnate a mano, com'è scritta ognuna e per dove porta.
    cloud: Vec<Componenti>,
    /// Le cartelle degli scaricati, per dove porta ognuna.
    scaricati: Vec<Componenti>,
}

impl fmt::Debug for Perimetro {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Perimetro").field("radici", &self.radici.len()).field("vietate", &self.vietate.len()).finish_non_exhaustive()
    }
}

impl Perimetro {
    /// Controlla la richiesta. `sistema` sono le cartelle da non leggere mai
    /// ([`cartelle_di_sistema`]), `fissa` dice se un'unità è un disco del PC (`sistema::unita_fissa`),
    /// `risolvi` dove porta davvero una cartella, con un errore se è un file (`sistema::percorso_risolto`),
    /// `file_system` come si chiama il suo file system (`sistema::file_system`).
    ///
    /// `RadiceRifiutata` per l'intera richiesta se una radice non va bene, se non ne resta nessuna, o se
    /// non si può garantire un divieto: un'esclusa segue le stesse regole di una radice e deve
    /// esistere, perché saltarla vorrebbe dire leggere in silenzio ciò che si voleva tenere fuori. Lo stesso per una
    /// cartella del cloud segnata a mano: saltata, i suoi file sembrerebbero solo di questo PC. Il file system conta
    /// solo per le radici: dalle altre non si legge. Una cartella degli scaricati deve stare in ciò che si legge.
    ///
    /// Lo stesso per una radice dentro un repository git: `.git` le sta sopra, e visitandola non si
    /// vedrebbe. `esiste` (`sistema::esiste`) si chiede solo per i `.git` delle cartelle sopra le radici, per
    /// dove portano; se non si può sapere, si rifiuta. La radice di un repository invece passa: la salta la visita.
    /// Una cartella degli scaricati no, nemmeno se il repository è lei: di lei si chiede anche il suo `.git`, e quelli
    /// fino alla radice.
    pub fn nuovo(
        r: &Richiesta,
        sistema: &[PathBuf],
        fissa: impl Fn(&Path) -> bool,
        risolvi: impl Fn(&Path) -> io::Result<PathBuf>,
        esiste: impl Fn(&Path) -> io::Result<bool>,
        file_system: impl Fn(&Path) -> Option<String>,
    ) -> Result<Self, Rifiuto> {
        let no = |quale: Option<Quale>| Rifiuto { codice: Codice::RadiceRifiutata, quale };
        // Le cartelle di un elenco, ognuna col suo posto.
        let esamina_tutte = |elenco: &[String], quale: fn(u32) -> Quale| -> Result<Vec<(Quale, Esaminata)>, Rifiuto> {
            let una = |(posto, testo): (u32, &String)| {
                let quale = quale(posto);
                esamina(Path::new(testo), &fissa, &risolvi).map(|e| (quale, e)).ok_or(no(Some(quale)))
            };
            (0..).zip(elenco).map(una).collect()
        };

        let mut vietate = Vec::new();
        for voce in sistema {
            vietate.extend(da_vietare(voce, &risolvi).ok_or(no(Some(Quale::Sistema)))?);
        }
        let mut radici = esamina_tutte(&r.radici, Quale::Radice)?;
        if let Some((quale, _)) = radici.iter().find(|(_, e)| e.vietata_da(&vietate) || !adatto(&e.percorso, &file_system)) {
            return Err(no(Some(*quale)));
        }
        for (_, e) in esamina_tutte(&r.escluse, Quale::Esclusa)? {
            vietate.extend([Vietata::Cartella(e.scritta), Vietata::Cartella(e.vera)]);
        }
        let cloud = esamina_tutte(&r.cloud, Quale::Cloud)?.into_iter().flat_map(|(_, e)| [e.scritta, e.vera]).collect();
        radici.retain(|(_, e)| !e.vietata_da(&vietate));
        if radici.is_empty() {
            return Err(no(None));
        }
        // Vale anche per una radice che è `.git` o ci sta dentro: `.git` è allora una delle cartelle sopra, o lei stessa.
        let repository = |c: &Path| !matches!(esiste(&c.join(".git")), Ok(false));
        if let Some((quale, _)) = radici.iter().find(|(_, e)| e.percorso.ancestors().skip(1).any(repository)) {
            return Err(no(Some(*quale)));
        }
        let (radici, ammesse) = radici.into_iter().map(|(_, e)| (e.percorso, e.vera)).unzip();
        let mut p = Self { radici, ammesse, vietate, cloud, scaricati: Vec::new() };
        for (quale, e) in esamina_tutte(&r.scaricati, Quale::Scaricati)? {
            // Sopra la radice si è già guardato.
            let mut fino_alla_radice = e.percorso.ancestors().take_while(|c| p.cartella_ammessa(c));
            if e.vietata_da(&p.vietate) || !p.cartella_ammessa(&e.percorso) || fino_alla_radice.any(repository) {
                return Err(no(Some(quale)));
            }
            p.scaricati.push(e.vera);
        }
        Ok(p)
    }

    /// Controlla la cartella `dati`, dove il motore scrive, con le regole delle radici, e la dà risolta. In più dev'essere
    /// scritta per dove porta davvero, e fuori da ciò che si legge. Le cartelle di sistema invece vanno bene: il suo
    /// posto è `%LOCALAPPDATA%`, anche se la radice è tutta la cartella utente, perché `AppData` non si legge.
    pub fn dati(
        &self,
        dati: &str,
        fissa: impl Fn(&Path) -> bool,
        risolvi: impl Fn(&Path) -> io::Result<PathBuf>,
        file_system: impl Fn(&Path) -> Option<String>,
    ) -> Result<PathBuf, Rifiuto> {
        esamina(Path::new(dati), &fissa, &risolvi)
            .filter(|e| e.scritta == e.vera && adatto(&e.percorso, &file_system) && !self.cartella_ammessa(&e.percorso))
            .map(|e| e.percorso)
            .ok_or(Codice::DatiNonScrivibili.into())
    }

    /// Se la cartella, già risolta, è una di quelle degli scaricati: proprio lei, non una che ci sta dentro.
    pub(crate) fn di_scaricati(&self, cartella: &Path) -> bool {
        componenti(cartella).is_some_and(|c| self.scaricati.contains(&c))
    }

    /// Se la cartella, già risolta, è una di quelle del cloud segnate a mano, o ci sta dentro.
    pub(crate) fn nel_cloud(&self, cartella: &Path) -> bool {
        componenti(cartella).is_some_and(|c| self.cloud.iter().any(|n| c.starts_with(n)))
    }

    /// Le radici da percorrere, già risolte: da usare al posto di quelle della richiesta.
    pub fn radici(&self) -> &[PathBuf] {
        &self.radici
    }

    /// Le [`radici`](Self::radici) che non stanno dentro un'altra: percorrendo queste ogni cartella si
    /// incontra una volta sola. Di due uguali resta la prima.
    pub(crate) fn radici_esterne(&self) -> impl Iterator<Item = &Path> {
        let dentro_un_altra = |i: usize| {
            let questa = &self.ammesse[i];
            self.ammesse.iter().enumerate().any(|(j, a)| j != i && questa.starts_with(a) && (a.len() < questa.len() || j < i))
        };
        self.radici.iter().enumerate().filter(move |(i, _)| !dentro_un_altra(*i)).map(|(_, r)| r.as_path())
    }

    /// Se la cartella si può leggere: sta in una radice e non in una vietata o esclusa.
    ///
    /// Guarda solo il testo: `p` va composto dalle [`radici`](Self::radici) coi nomi dati dall'elenco
    /// delle cartelle, senza attraversare collegamenti (`sistema::reparse_di`). Un nome che Windows
    /// aprirebbe come un altro (`Dati.`, `Dati `) dà `false`.
    pub fn cartella_ammessa(&self, p: &Path) -> bool {
        componenti(p).is_some_and(|c| self.ammesse.iter().any(|a| c.starts_with(a)) && !self.vietate.iter().any(|v| v.copre(&c)))
    }
}

/// Un percorso della richiesta che ha passato i controlli sulla forma e sull'unità.
struct Esaminata {
    scritta: Componenti,
    vera: Componenti,
    percorso: PathBuf,
}

impl Esaminata {
    /// Com'è scritta o per dove porta.
    fn vietata_da(&self, vietate: &[Vietata]) -> bool {
        vietate.iter().any(|v| v.copre(&self.scritta) || v.copre(&self.vera))
    }
}

fn esamina(p: &Path, fissa: &impl Fn(&Path) -> bool, risolvi: &impl Fn(&Path) -> io::Result<PathBuf>) -> Option<Esaminata> {
    let scritta = componenti(p)?;
    // Prima l'unità, senza toccare il percorso: risolvere un'unità di rete sveglierebbe chi sta in rete.
    if !fissa(p.ancestors().last()?) {
        return None;
    }
    let (percorso, vera) = risolto(risolvi(p).ok()?)?;
    fissa(&percorso).then_some(Esaminata { scritta, vera, percorso })
}

/// Se il file system della cartella è uno di quelli da cui si legge. Se non si sa, no.
fn adatto(p: &Path, file_system: &impl Fn(&Path) -> Option<String>) -> bool {
    file_system(p).is_some_and(|nome| FILE_SYSTEM.iter().any(|f| nome.eq_ignore_ascii_case(f)))
}

/// Una cartella da non leggere, con tutto ciò che contiene.
enum Vietata {
    /// Questa.
    Cartella(Componenti),
    /// Con questo nome, alla radice di qualunque unità.
    OgniUnita(String),
    /// Con questo nome, ovunque.
    Ovunque(String),
}

impl Vietata {
    fn copre(&self, c: &[String]) -> bool {
        match self {
            Self::Cartella(base) => c.starts_with(base),
            Self::OgniUnita(nome) => c.get(1) == Some(nome),
            Self::Ovunque(nome) => c.contains(nome),
        }
    }
}

/// Cosa vietare per una voce dell'elenco di sistema: un modello ([`cartelle_di_sistema`]), oppure una
/// cartella com'è scritta e, se esiste, dove porta. `None` se non si può sapere cosa vietare.
fn da_vietare(voce: &Path, risolvi: &impl Fn(&Path) -> io::Result<PathBuf>) -> Option<Vec<Vietata>> {
    let testo = voce.to_str()?;
    // Un nome che `componenti` non accetta non coprirebbe mai niente: il divieto sparirebbe in silenzio.
    let nome = |n: &str| (!n.is_empty() && !n.contains(['\\', '/', '*']) && nome_semplice(n)).then(|| minuscolo(n));
    if let Some(n) = testo.strip_prefix(r"*:\") {
        return Some(vec![Vietata::OgniUnita(nome(n)?)]);
    }
    if let Some(n) = testo.strip_prefix(r"**\") {
        return Some(vec![Vietata::Ovunque(nome(n)?)]);
    }
    let mut forme = vec![Vietata::Cartella(componenti(voce)?)];
    match risolvi(voce) {
        Ok(vera) => forme.push(Vietata::Cartella(risolto(vera)?.1)),
        // Non c'è niente da leggere; resta vietato il nome.
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(_) => return None,
    }
    Some(forme)
}

/// Toglie `\\?\` alla forma risolta e la ricontrolla: ciò che senza prefisso cambierebbe significato
/// (UNC, volumi senza lettera, nomi con punto o spazio finale) dà `None`.
pub(crate) fn risolto(p: PathBuf) -> Option<(PathBuf, Componenti)> {
    let testo = p.to_str()?;
    let percorso = PathBuf::from(testo.strip_prefix(r"\\?\").unwrap_or(testo));
    let componenti = componenti(&percorso)?;
    Some((percorso, componenti))
}

/// Carattere per carattere: `str::to_lowercase` cambia la sigma secondo la posizione.
fn minuscolo(s: &str) -> String {
    s.chars().flat_map(char::to_lowercase).collect()
}

/// `None` se il percorso non è nella forma `X:\a\b`, o se Windows lo leggerebbe diversamente da com'è
/// scritto. Si guarda il testo: `Path::components` accetta `/` e toglie `.` e barre doppie.
#[cfg(windows)]
pub(crate) fn componenti(p: &Path) -> Option<Componenti> {
    let testo = p.to_str()?;
    let (unita, resto) = testo.split_once('\\')?;
    if !matches!(unita.as_bytes(), [lettera, b':'] if lettera.is_ascii_alphabetic()) {
        return None;
    }
    let mut c = vec![minuscolo(unita)];
    let resto = resto.strip_suffix('\\').unwrap_or(resto);
    if resto.is_empty() {
        // `X:\` sì, `X:\\` no.
        return (testo.len() == 3).then_some(c);
    }
    for nome in resto.split('\\') {
        if !nome_semplice(nome) {
            return None;
        }
        c.push(minuscolo(nome));
    }
    Some(c)
}

/// Un nome che Windows apre così com'è scritto.
#[cfg(windows)]
pub(crate) fn nome_semplice(nome: &str) -> bool {
    let vietato = |c: char| c < ' ' || matches!(c, '<' | '>' | ':' | '"' | '/' | '|' | '?' | '*');
    !nome.is_empty() && !nome.ends_with(['.', ' ']) && !nome.contains(vietato) && !dispositivo(nome)
}

/// Fuori da Windows ogni nome si apre com'è scritto.
#[cfg(not(windows))]
pub(crate) fn nome_semplice(_nome: &str) -> bool {
    true
}

/// `NUL`, `COM1`… anche con un'estensione.
#[cfg(windows)]
fn dispositivo(nome: &str) -> bool {
    let base = nome.split('.').next().unwrap_or(nome).trim_end_matches(' ').to_ascii_uppercase();
    if matches!(base.as_str(), "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$") {
        return true;
    }
    let numero = base.strip_prefix("COM").or_else(|| base.strip_prefix("LPT"));
    numero.is_some_and(|n| matches!(n, "¹" | "²" | "³") || matches!(n.as_bytes(), [b'0'..=b'9']))
}

#[cfg(not(windows))]
pub(crate) fn componenti(p: &Path) -> Option<Componenti> {
    use std::path::Component;
    let mut pezzi = p.components();
    if pezzi.next() != Some(Component::RootDir) {
        return None;
    }
    pezzi.map(|c| if let Component::Normal(nome) = c { nome.to_str().map(minuscolo) } else { None }).collect()
}

/// Le cartelle da non leggere mai, da passare a [`Perimetro::nuovo`]. I valori fissi ci sono sempre:
/// una variabile d'ambiente mancante o cambiata non toglie la protezione. Fuori da Windows è vuoto.
///
/// Solo cartelle che ogni PC con Windows ha. Quelle da saltare di una persona arrivano in `Richiesta::escluse`, e
/// valgono allo stesso modo.
///
/// Oltre ai percorsi ci sono due modelli, con `*` che in un nome vero non può esserci: `*:\Windows` è la
/// cartella `Windows` alla radice di ogni unità, `**\AppData` ogni cartella `AppData`.
pub fn cartelle_di_sistema() -> Vec<PathBuf> {
    #[cfg(windows)]
    return da_variabili(|nome| std::env::var_os(nome));
    #[cfg(not(windows))]
    Vec::new()
}

#[cfg(windows)]
fn da_variabili(variabile: impl Fn(&str) -> Option<std::ffi::OsString>) -> Vec<PathBuf> {
    // I percorsi servono oltre ai modelli: di loro si vieta anche il posto dove portano.
    let fisse = [
        r"C:\Windows", r"C:\Program Files", r"C:\Program Files (x86)", r"C:\ProgramData",
        r"*:\Windows", r"*:\Windows.old", r"*:\Program Files", r"*:\Program Files (x86)", r"*:\ProgramData", r"*:\$Recycle.Bin",
        r"*:\System Volume Information", r"*:\Recovery", r"*:\$WINDOWS.~BT", r"*:\$Windows.~WS",
        r"**\AppData",
    ];
    let valore = |nome: &str| variabile(nome).filter(|v| !v.is_empty()).map(PathBuf::from);
    let mut tutte: Vec<PathBuf> = fisse.iter().map(PathBuf::from).collect();
    tutte.extend(["SystemRoot", "ProgramFiles", "ProgramFiles(x86)", "ProgramData", "APPDATA", "LOCALAPPDATA"].into_iter().filter_map(valore));
    // Anche `LocalLow`, se la propria AppData porta altrove.
    tutte.extend(valore("USERPROFILE").map(|p| p.join("AppData")));
    tutte
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::prove::ntfs;

    fn richiesta(radici: &[&str], escluse: &[&str]) -> Richiesta {
        let testi = |t: &[&str]| t.iter().map(|s| s.to_string()).collect();
        Richiesta { radici: testi(radici), escluse: testi(escluse), dati: String::new(), minimo_byte: 0, cloud: vec![], parole_versione: vec![], ore_recente: 24, scaricati: vec![] }
    }

    /// Prove su cartelle temporanee vere, uguali sui tre sistemi.
    #[test]
    fn cartelle_vere() {
        let t = tempfile::tempdir().unwrap();
        let base = crate::sistema::percorso_risolto(t.path()).unwrap();
        for c in ["buona", "buona/no", "buona/no/sotto", "buona/nota", "vietata/sotto"] {
            std::fs::create_dir_all(base.join(c)).unwrap();
        }
        let testo = |c: &str| t.path().join(c).to_str().unwrap().to_owned();
        let sistema = [t.path().join("vietata")];
        let nuovo = |radici: &[&str], escluse: &[&str]| {
            Perimetro::nuovo(&richiesta(radici, escluse), &sistema, crate::sistema::unita_fissa, crate::sistema::percorso_risolto, crate::prove::esiste_sotto(t.path()), ntfs)
        };

        let p = nuovo(&[&testo("buona")], &[&testo("buona").replace("buona", "buona/no").replace('/', std::path::MAIN_SEPARATOR_STR)]).unwrap();
        let radice = p.radici()[0].clone();
        assert_eq!(crate::sistema::percorso_risolto(&radice).unwrap(), base.join("buona"));
        assert!(p.cartella_ammessa(&radice));
        assert!(p.cartella_ammessa(&radice.join("nota")));
        assert!(!p.cartella_ammessa(&radice.join("no")));
        assert!(!p.cartella_ammessa(&radice.join("no").join("sotto")));

        assert_eq!(nuovo(&[&testo("vietata")], &[]).err().map(|r| r.codice), Some(Codice::RadiceRifiutata));
        assert_eq!(nuovo(&[&testo("manca")], &[]).err().map(|r| r.codice), Some(Codice::RadiceRifiutata));

        // Un file non è né una radice né un'esclusa: `cartella_ammessa` non lo fermerebbe mai.
        std::fs::write(base.join("buona").join("segreto.pdf"), "x").unwrap();
        let file = t.path().join("buona").join("segreto.pdf").to_str().unwrap().to_owned();
        assert_eq!(nuovo(&[&testo("buona")], &[&file]).err().map(|r| r.codice), Some(Codice::RadiceRifiutata));
        assert_eq!(nuovo(&[&file], &[]).err().map(|r| r.codice), Some(Codice::RadiceRifiutata));
        let tutta = nuovo(&[t.path().to_str().unwrap()], &[]).unwrap();
        assert!(tutta.cartella_ammessa(&tutta.radici()[0].join("buona")));
        assert!(!tutta.cartella_ammessa(&tutta.radici()[0].join("vietata").join("sotto")));
    }

    /// `.git` sta sopra la radice: percorrendola non si incontrerebbe mai.
    #[test]
    fn radice_dentro_un_repository() {
        let t = tempfile::tempdir().unwrap();
        for c in ["repo/.git/hooks", "repo/docs/a", "albero/sotto", "buona/.gitignore"] {
            std::fs::create_dir_all(t.path().join(c)).unwrap();
        }
        std::fs::write(t.path().join("albero").join(".git"), "gitdir: x").unwrap();
        let testo = |c: &str| c.split('/').fold(t.path().to_path_buf(), |p, s| p.join(s)).to_str().unwrap().to_owned();
        let nuovo = |radici: &[&str], escluse: &[&str]| {
            Perimetro::nuovo(&richiesta(radici, escluse), &[], crate::sistema::unita_fissa, crate::sistema::percorso_risolto, crate::prove::esiste_sotto(t.path()), ntfs)
        };
        for no in ["repo/docs", "repo/docs/a", "albero/sotto", "repo/.git", "repo/.git/hooks"] {
            assert_eq!(nuovo(&[&testo(no)], &[]).err().map(|r| r.codice), Some(Codice::RadiceRifiutata), "{no}");
            assert_eq!(nuovo(&[&testo("buona"), &testo(no)], &[]).err().map(|r| r.codice), Some(Codice::RadiceRifiutata), "{no}");
        }
        // Chi lo contiene, o è il repository, passa: lo salta la visita.
        for si in ["buona", "buona/.gitignore", "repo", "albero"] {
            assert!(nuovo(&[&testo(si)], &[]).is_ok(), "{si}");
        }
        // Una radice già tolta da un'esclusa non si legge: non conta.
        assert!(nuovo(&[&testo("buona"), &testo("repo/docs")], &[&testo("repo/docs")]).is_ok());

        // Si chiede solo di `.git`, e solo sopra la radice; se non si sa, si rifiuta.
        let radice = risolto(crate::sistema::percorso_risolto(&t.path().join("buona")).unwrap()).unwrap().0;
        let chiesti = std::cell::RefCell::new(Vec::new());
        let nota = |p: &Path| {
            chiesti.borrow_mut().push(p.to_path_buf());
            Ok(false)
        };
        let con = |esiste: &dyn Fn(&Path) -> io::Result<bool>| Perimetro::nuovo(&richiesta(&[&testo("buona")], &[]), &[], |_| true, crate::sistema::percorso_risolto, esiste, ntfs);
        assert!(con(&nota).is_ok());
        assert_eq!(chiesti.take(), radice.ancestors().skip(1).map(|a| a.join(".git")).collect::<Vec<_>>());
        assert_eq!(con(&|_| Err(io::ErrorKind::PermissionDenied.into())).err().map(|r| r.codice), Some(Codice::RadiceRifiutata));
    }

    /// Il rifiuto dice quale cartella non va, col suo posto nella richiesta, e non il percorso.
    #[test]
    fn errore_dice_quale_cartella() {
        let t = tempfile::tempdir().unwrap();
        let base = crate::prove::vera(t.path());
        for c in ["a", "a/no", "b", "repo/.git", "repo/sotto", "riservata", "a/dentro/.git", "a/dentro/x/y"] {
            std::fs::create_dir_all(base.join(c)).unwrap();
        }
        let testo = |c: &str| c.split('/').fold(base.clone(), |p, s| p.join(s)).to_str().unwrap().to_owned();
        let testi = |c: &[&str]| c.iter().map(|c| testo(c)).collect::<Vec<_>>();
        let rifiuto_con = |radici: &[&str], escluse: &[&str], cloud: &[&str], scaricati: &[&str]| {
            let r = Richiesta { cloud: testi(cloud), escluse: testi(escluse), radici: testi(radici), scaricati: testi(scaricati), ..richiesta(&[], &[]) };
            let sistema = [base.join("riservata")];
            let e = Perimetro::nuovo(&r, &sistema, crate::sistema::unita_fissa, crate::sistema::percorso_risolto, crate::prove::esiste_sotto(&base), ntfs).err()?;
            assert_eq!(e.codice, Codice::RadiceRifiutata);
            Some(e.quale)
        };
        let rifiuto = |radici: &[&str], escluse: &[&str], cloud: &[&str]| rifiuto_con(radici, escluse, cloud, &[]);
        assert_eq!(rifiuto(&["a", "b"], &["a/no", "manca"], &[]), Some(Some(Quale::Esclusa(1))));
        assert_eq!(rifiuto(&["a", "manca"], &["manca"], &["manca"]), Some(Some(Quale::Radice(1))));
        assert_eq!(rifiuto(&["a", "b", "riservata"], &[], &[]), Some(Some(Quale::Radice(2))));
        assert_eq!(rifiuto(&["a"], &["a/no"], &["b", "a", "manca"]), Some(Some(Quale::Cloud(2))));
        // Il posto è quello della richiesta, anche se prima se ne è tolta una.
        assert_eq!(rifiuto(&["a/no", "b", "repo/sotto"], &["a/no"], &[]), Some(Some(Quale::Radice(2))));
        // Non è colpa di una sola.
        assert_eq!(rifiuto(&[], &[], &[]), Some(None));
        assert_eq!(rifiuto(&["a", "a/no"], &["a"], &[]), Some(None));
        assert_eq!(rifiuto(&["a", "b"], &["a/no"], &["b"]), None);
        // Gli scaricati stanno in ciò che si legge: una radice, o una sua sottocartella.
        assert_eq!(rifiuto_con(&["a", "b"], &[], &[], &["a/no", "b"]), None);
        for (no, escluse) in [("b", &[][..]), ("manca", &[]), ("a/no", &["a/no"]), ("riservata", &[])] {
            assert_eq!(rifiuto_con(&["a"], escluse, &[], &["a", no]), Some(Some(Quale::Scaricati(1))), "{no}");
        }
        // In un repository la visita non entra: resterebbero vuoti senza dire perché. Anche se il repository è una radice.
        for no in ["a/dentro", "a/dentro/x", "a/dentro/x/y", "repo", "repo/sotto"] {
            assert_eq!(rifiuto_con(&["a", "repo"], &[], &[], &["a", no]), Some(Some(Quale::Scaricati(1))), "{no}");
        }
        // Se non si sa, non va bene; e si chiede solo dentro ciò che si legge.
        let chiesti = std::cell::RefCell::new(Vec::new());
        let nota = |p: &Path| {
            chiesti.borrow_mut().push(p.to_path_buf());
            if p.starts_with(base.join("a")) { Err(io::ErrorKind::PermissionDenied.into()) } else { Ok(false) }
        };
        let r = Richiesta { scaricati: testi(&["a/dentro/x"]), ..richiesta(&[&testo("a")], &[]) };
        let e = Perimetro::nuovo(&r, &[], |_| true, crate::sistema::percorso_risolto, nota, ntfs).err();
        assert_eq!(e, Some(Rifiuto { codice: Codice::RadiceRifiutata, quale: Some(Quale::Scaricati(0)) }));
        let sopra = base.join("a").ancestors().skip(1).count();
        assert_eq!(chiesti.take()[sopra..], [base.join("a").join("dentro").join("x").join(".git")]);

        let guasto = |p: &Path| if p.ends_with("riservata") { Err(io::ErrorKind::PermissionDenied.into()) } else { crate::sistema::percorso_risolto(p) };
        let e = Perimetro::nuovo(&richiesta(&[&testo("a")], &[]), &[base.join("riservata")], |_| true, guasto, |_| Ok(false), ntfs).err();
        assert_eq!(e, Some(Rifiuto { codice: Codice::RadiceRifiutata, quale: Some(Quale::Sistema) }));
    }

    /// Un'unità cloud in streaming si dichiara un disco fisso: la tradisce il file system.
    #[test]
    fn solo_ntfs_e_refs() {
        let t = tempfile::tempdir().unwrap();
        let base = crate::prove::vera(t.path());
        for c in ["a", "b", "dati"] {
            std::fs::create_dir(base.join(c)).unwrap();
        }
        let testo = |c: &str| base.join(c).to_str().unwrap().to_owned();
        let con = |radici: &[&str], escluse: &[&str], nome: Option<&str>| {
            // Solo `b` sta altrove.
            let fs = |p: &Path| if p.ends_with("b") { nome.map(str::to_owned) } else { ntfs(p) };
            Perimetro::nuovo(&richiesta(radici, escluse), &[], |_| true, crate::sistema::percorso_risolto, |_| Ok(false), fs)
        };
        let (a, b) = (testo("a"), testo("b"));
        for no in [Some("FAT32"), Some("Google Drive"), Some("exFAT"), Some("NTFS2"), Some(""), None] {
            assert_eq!(con(&[&a, &b], &[], no).err(), Some(Rifiuto { codice: Codice::RadiceRifiutata, quale: Some(Quale::Radice(1)) }), "{no:?}");
            // Da un'esclusa non si legge.
            assert!(con(&[&a], &[&b], no).is_ok(), "{no:?}");
        }
        for si in ["NTFS", "ReFS", "refs"] {
            assert!(con(&[&a, &b], &[], Some(si)).is_ok(), "{si}");
        }
        let p = con(&[&a], &[], None).unwrap();
        let dati = |nome: &str| p.dati(&testo("dati"), |_| true, crate::sistema::percorso_risolto, |_| Some(nome.to_owned()));
        assert_eq!(dati("FAT32"), Err(Codice::DatiNonScrivibili.into()));
        assert_eq!(dati("NTFS"), Ok(base.join("dati")));
    }

    #[test]
    fn dati_come_le_radici() {
        let t = tempfile::tempdir().unwrap();
        let base = crate::prove::vera(t.path());
        for c in ["r/sotto", "r/no/dati", "r/AppData/Local/isola", "dati/sotto"] {
            std::fs::create_dir_all(base.join(c)).unwrap();
        }
        std::fs::write(base.join("file"), "x").unwrap();
        crate::prove::collega(&base.join("porta"), &base.join("dati"));
        let testo = |c: &str| c.split('/').fold(base.clone(), |p, s| p.join(s)).to_str().unwrap().to_owned();
        let p = Perimetro::nuovo(
            &richiesta(&[&testo("r")], &[&testo("r/no")]), &[base.join("r").join("AppData")], |_| true, crate::sistema::percorso_risolto, |_| Ok(false), ntfs,
        )
        .unwrap();
        let dati = |testo: &str| p.dati(testo, crate::sistema::unita_fissa, crate::sistema::percorso_risolto, ntfs);
        let no = Err(Codice::DatiNonScrivibili.into());
        for c in ["r", "r/sotto", "manca", "file", "porta", "porta/sotto"] {
            assert_eq!(dati(&testo(c)), no, "{c}");
        }
        for c in ["", ".", "dati", r"\\server\dati", r"\\?\UNC\server\dati"] {
            assert_eq!(dati(c), no, "{c}");
        }
        assert_eq!(p.dati(&testo("dati"), |_| false, crate::sistema::percorso_risolto, ntfs), no, "non su un disco fisso");
        // Dentro la radice ma dove non si legge: è il posto normale, se si sceglie tutta la cartella utente.
        for c in ["dati", "dati/sotto", "r/AppData/Local/isola", "r/no/dati"] {
            assert_eq!(dati(&testo(c)), Ok(PathBuf::from(testo(c))), "{c}");
        }
        crate::prove::scollega(&base.join("porta"));
    }

    #[test]
    fn debug_senza_percorsi() {
        let t = tempfile::tempdir().unwrap();
        let radice = t.path().join("segreto");
        std::fs::create_dir(&radice).unwrap();
        let p = Perimetro::nuovo(&richiesta(&[radice.to_str().unwrap()], &[]), &[], |_| true, crate::sistema::percorso_risolto, crate::prove::esiste_sotto(t.path()), ntfs).unwrap();
        for testo in [format!("{p:?}"), format!("{p:#?}")] {
            assert!(!testo.contains("segreto") && testo.contains("radici: 1"), "{testo}");
        }
    }

    #[cfg(windows)]
    mod windows {
        use super::*;

        const SISTEMA: [&str; 4] = [r"C:\Windows", r"C:\Program Files", r"C:\Riservata", r"**\AppData"];

        fn sistema() -> Vec<PathBuf> {
            SISTEMA.iter().map(PathBuf::from).collect()
        }

        /// Come risponde Windows: la forma `\\?\`.
        fn uguale(p: &Path) -> io::Result<PathBuf> {
            Ok(PathBuf::from(format!(r"\\?\{}", p.display())))
        }

        /// Un finto che sostituisce l'inizio `da` con `a`, qualunque sia il resto.
        fn porta(da: &'static str, a: &'static str) -> impl Fn(&Path) -> io::Result<PathBuf> {
            move |p| match p.to_str().unwrap().strip_prefix(da) {
                Some(resto) => Ok(PathBuf::from(format!("{a}{resto}"))),
                None => uguale(p),
            }
        }

        fn con(radici: &[&str], escluse: &[&str], risolvi: impl Fn(&Path) -> io::Result<PathBuf>) -> Result<Perimetro, Rifiuto> {
            Perimetro::nuovo(&richiesta(radici, escluse), &sistema(), |_| true, risolvi, |_| Ok(false), ntfs)
        }

        #[track_caller]
        fn rifiutata(esito: Result<Perimetro, Rifiuto>, cosa: &str) {
            assert_eq!(esito.err().map(|r| r.codice), Some(Codice::RadiceRifiutata), "{cosa}");
        }

        #[test]
        fn forme_rifiutate() {
            for radice in [
                r"\\server\x", r"\\?\C:\x", r"\\.\C:", r"\\?\UNC\server\x", r"\??\C:\x", r"\\localhost\C$\Riservata", "relativo\\x", r"C:\a\..\Windows",
                // Relative all'unità o alla cartella corrente.
                "", ".", "..", "C:", "C:x", r"\x", r"C:\.", r"C:\a\.\b", r"C:\..",
                // Barre dritte e doppie.
                "C:/x", r"C:\a/b", "C:/Windows", r"C:\\Windows", r"C:\a\\b", r"C:\a\\",
                // Flussi alternativi.
                r"C:\x:y", r"C:\Riservata::$INDEX_ALLOCATION", r"C:\x:$DATA",
                // Punti e spazi finali, che Windows toglie.
                r"C:\Riservata.", r"C:\Riservata ", r"C:\Riservata. .", r"C:\Riservata.\a", r"C:\Riservata \a", r"C:\...", r"C:\ ",
                // Caratteri vietati e di controllo, e il segnaposto dei nostri modelli.
                r"C:\*", r"C:\Users\*\AppData", r"C:\a?", "C:\\a\0", "C:\\a\n", r"C:\a|b", "C:\\a\"b", r"C:\<a>",
                // Dispositivi, anche con estensione.
                r"C:\NUL", r"C:\con", r"C:\a\Com1.txt", r"C:\a\LPT¹", r"C:\aux .x\b", r"C:\CONIN$",
                // Unità che non sono una lettera, spazi davanti.
                r"è:\x", r"CC:\x", r"1:\x", r" C:\x",
            ] {
                rifiutata(con(&[radice], &[], uguale), radice);
                rifiutata(con(&[r"C:\Dati"], &[radice], uguale), &format!("esclusa {radice}"));
            }
            rifiutata(con(&[], &[], uguale), "elenco vuoto");
            rifiutata(con(&[r"C:\Dati", r"\\server\x"], &[], uguale), "una sola cattiva basta");
        }

        #[test]
        fn forme_ammesse() {
            for radice in [r"C:\", r"c:\dati", r"C:\Dati\", r"D:\a.b\.nascosta", r"C:\Perché no\ davanti", r"C:\Console\com10", r"C:\Riservatamente", r"C:\Users"] {
                assert!(con(&[radice], &[], uguale).is_ok(), "{radice}");
            }
        }

        #[test]
        fn dentro_il_sistema_rifiutata() {
            for radice in [r"C:\Windows", r"C:\Windows\", r"c:\WINDOWS\System32", r"C:\riservata\Sviluppo", r"C:\Program Files\x", r"C:\Users\Altro\appdata", r"C:\Users\Altro\AppData\Local\Temp"] {
                rifiutata(con(&[radice], &[], uguale), radice);
            }
        }

        #[test]
        fn unita_non_fissa_rifiutata() {
            let fissa = |p: &Path| !p.starts_with(r"N:\");
            let prova = |radici: &[&str], escluse: &[&str], risolvi: &dyn Fn(&Path) -> io::Result<PathBuf>| {
                Perimetro::nuovo(&richiesta(radici, escluse), &sistema(), fissa, risolvi, |_| Ok(false), ntfs)
            };
            // Di rete già a vederla: non si prova nemmeno a risolverla, sveglierebbe chi sta in rete.
            let mai = |p: &Path| if p.starts_with("N:") { panic!("risolta") } else { uguale(p) };
            rifiutata(prova(&[r"N:\"], &[], &mai), "di rete");
            rifiutata(prova(&[r"N:\foto"], &[], &mai), "di rete");
            rifiutata(prova(&[r"C:\Dati"], &[r"N:\foto"], &mai), "esclusa di rete");
            // Fissa a vederla, ma porta altrove.
            rifiutata(prova(&[r"C:\Dati"], &[], &porta(r"C:\Dati", r"\\?\N:\foto")), "porta in rete");
            rifiutata(prova(&[r"C:\Dati"], &[], &porta(r"C:\Dati", r"\\?\UNC\server\foto")), "porta in UNC");
            assert!(prova(&[r"C:\Dati"], &[], &uguale).is_ok());
        }

        /// Il volume si chiede sul percorso risolto intero: può essere montato in una cartella.
        #[test]
        fn volume_montato_in_una_cartella() {
            let fissa = |p: &Path| !p.starts_with(r"C:\mnt\chiavetta");
            rifiutata(Perimetro::nuovo(&richiesta(&[r"C:\mnt\chiavetta\x"], &[]), &[], fissa, uguale, |_| Ok(false), ntfs), "chiavetta");
        }

        #[test]
        fn si_guarda_dove_porta() {
            for (radice, a) in [
                (r"W:\", r"\\?\C:\Riservata\"),                       // subst W: C:\Riservata
                (r"W:\Sviluppo", r"\\?\C:\Riservata\Sviluppo"),
                (r"C:\PROGRA~1", r"\\?\C:\Program Files"),       // nome corto 8.3
                (r"C:\Dati\link", r"\\?\C:\Windows"),            // giunzione
                (r"C:\Dati\link\sotto", r"\\?\C:\Users\Altro\AppData\Local"),
                (r"C:\Dati", r"\\?\Volume{0a1b}\x"),             // volume senza lettera
                (r"C:\Dati", r"\\?\C:\Riservata.\x"),                 // nome che senza `\\?\` cambia significato
                (r"C:\Dati", r"\\?\GLOBALROOT\Device\x"),
                (r"C:\Dati", "relativo"),
            ] {
                rifiutata(con(&[radice], &[], porta(radice, a)), a);
                // Anche accanto a una buona: non si toglie in silenzio, si rifiuta tutto.
                rifiutata(con(&[r"E:\Foto", radice], &[], porta(radice, a)), a);
            }
            // Vietata com'è scritta, anche se porta in un posto lecito.
            rifiutata(con(&[r"C:\Riservata\fuori"], &[], porta(r"C:\Riservata\fuori", r"\\?\D:\Dati")), "scritta in C:\\Riservata");
            // Un subst innocuo passa, ma da lì in poi si usa il percorso vero.
            let p = con(&[r"W:\foto"], &[], porta(r"W:\", r"\\?\D:\Dati\")).unwrap();
            assert_eq!(p.radici(), [PathBuf::from(r"D:\Dati\foto")]);
            assert!(p.cartella_ammessa(Path::new(r"D:\Dati\foto\2026")));
            assert!(!p.cartella_ammessa(Path::new(r"W:\foto")));
        }

        #[test]
        fn non_si_risolve_rifiutata() {
            for tipo in [io::ErrorKind::NotFound, io::ErrorKind::PermissionDenied, io::ErrorKind::Other] {
                rifiutata(con(&[r"C:\Dati"], &[], |p| if p == Path::new(r"C:\Dati") { Err(tipo.into()) } else { uguale(p) }), "radice");
                rifiutata(con(&[r"C:\Dati"], &[r"C:\Dati\no"], |p| if p.ends_with("no") { Err(tipo.into()) } else { uguale(p) }), "esclusa");
            }
        }

        #[test]
        fn sistema_risolto() {
            // C:\Riservata è una giunzione verso un altro disco.
            let risolvi = porta(r"C:\Riservata", r"\\?\D:\Altrove");
            rifiutata(con(&[r"D:\Altrove\x"], &[], &risolvi), "D:\\Altrove");
            let p = con(&[r"D:\", r"C:\"], &[], &risolvi).unwrap();
            assert!(!p.cartella_ammessa(Path::new(r"D:\altrove\x")) && !p.cartella_ammessa(Path::new(r"C:\Riservata")));
            // Profili spostati: vale anche il modello.
            rifiutata(con(&[r"E:\Utenti\Altro\AppData\x"], &[], porta(r"C:\Users", r"\\?\E:\Utenti")), "AppData spostata");

            // Se una cartella di sistema manca resta il testo; se c'è ma non si sa dove porta, si rifiuta.
            let guasto = |tipo: io::ErrorKind| move |p: &Path| if p == Path::new(r"C:\Riservata") { Err(tipo.into()) } else { uguale(p) };
            assert!(con(&[r"C:\Dati"], &[], guasto(io::ErrorKind::NotFound)).is_ok());
            rifiutata(con(&[r"C:\Riservata\x"], &[], guasto(io::ErrorKind::NotFound)), "resta il testo");
            rifiutata(con(&[r"C:\Dati"], &[], guasto(io::ErrorKind::PermissionDenied)), "sistema illeggibile");
            // Un valore di sistema che non si capisce non si salta in silenzio.
            rifiutata(Perimetro::nuovo(&richiesta(&[r"C:\Dati"], &[]), &[PathBuf::from("C:/ProgramData")], |_| true, uguale, |_| Ok(false), ntfs), "sistema malscritto");
        }

        #[test]
        fn cartella_ammessa_dentro_il_disco() {
            let p = con(&[r"C:\"], &[r"C:\Dati\Perché"], uguale).unwrap();
            for si in [r"C:\", r"C:\Riservatamente", r"C:\Dati", r"C:\Dati\Perché no", r"C:\Users\Altro", r"C:\Dati\AppData2", r"c:\DATI\x\"] {
                assert!(p.cartella_ammessa(Path::new(si)), "{si}");
            }
            for no in [
                r"C:\RISERVATA\x", r"C:\Riservata", r"C:\windows\System32", r"C:\Users\Altro\AppData", r"C:\Users\Altro\APPDATA\Local", r"C:\AppData", r"C:\Dati\a\b\AppData\x", r"C:\Dati\Perché", r"C:\DATI\PERCHÉ\x",
                r"D:\Dati", "Dati", "", r"\\?\C:\Dati", r"\\server\x",
                // Una cartella dal nome strano si aprirebbe come quella vera.
                r"C:\Riservata ", r"C:\Riservata.", r"C:\Dati\..\Riservata", "C:/Riservata", r"C:\Dati/../Riservata", r"C:\Riservata::$INDEX_ALLOCATION",
            ] {
                assert!(!p.cartella_ammessa(Path::new(no)), "{no}");
            }
        }

        #[test]
        fn fuori_dalle_radici_mai() {
            let p = con(&[r"C:\Dati"], &[], uguale).unwrap();
            assert!(p.cartella_ammessa(Path::new(r"C:\Dati\x")));
            assert!(!p.cartella_ammessa(Path::new(r"C:\")) && !p.cartella_ammessa(Path::new(r"C:\Dati2")));
        }

        #[test]
        fn nome_non_unicode_mai() {
            use std::os::windows::ffi::OsStringExt;
            let p = con(&[r"C:\"], &[], uguale).unwrap();
            assert!(!p.cartella_ammessa(&Path::new(r"C:\").join(std::ffi::OsString::from_wide(&[0x61, 0xD800]))));
        }

        #[test]
        fn esclusa_per_dove_porta() {
            // Esclusa scritta col nome corto, con un subst o attraverso una giunzione.
            for esclusa in [r"C:\Dati\PRIVAT~1", r"W:\", r"C:\link"] {
                let p = con(&[r"C:\Dati"], &[esclusa], porta(esclusa, r"\\?\C:\Dati\Privato personale")).unwrap();
                assert!(!p.cartella_ammessa(Path::new(r"C:\Dati\Privato personale\x")), "{esclusa}");
                assert!(p.cartella_ammessa(Path::new(r"C:\Dati\altro")));
            }
        }

        #[test]
        fn radice_tutta_esclusa() {
            // Se resta altro da leggere si toglie, altrimenti la richiesta non ha radici.
            let p = con(&[r"C:\Dati\a", r"D:\Foto"], &[r"C:\Dati"], uguale).unwrap();
            assert_eq!(p.radici(), [PathBuf::from(r"D:\Foto")]);
            rifiutata(con(&[r"C:\Dati"], &[r"c:\dati"], uguale), "niente da leggere");
            // Esclusa com'è scritta, anche se è una giunzione che porta fuori.
            let risolvi = porta(r"C:\E\link", r"\\?\D:\X");
            rifiutata(con(&[r"C:\E\link"], &[r"C:\E"], &risolvi), "niente da leggere");
            assert_eq!(con(&[r"C:\E\link", r"D:\Foto"], &[r"C:\E"], &risolvi).unwrap().radici(), [PathBuf::from(r"D:\Foto")]);
        }

        #[test]
        fn cartelle_di_sistema_senza_variabili() {
            let fisse = da_variabili(|_| None);
            for c in [r"C:\Windows", r"C:\Program Files", r"C:\Program Files (x86)", r"C:\ProgramData", r"C:\Users\Altro\AppData"] {
                rifiutata(Perimetro::nuovo(&richiesta(&[c], &[]), &fisse, |_| true, uguale, |_| Ok(false), ntfs), c);
            }
            assert!(Perimetro::nuovo(&richiesta(&[r"C:\Users\Altro\Downloads"], &[]), &fisse, |_| true, uguale, |_| Ok(false), ntfs).is_ok());
        }

        /// Una cartella che ha solo qualcuno si mette in `escluse`: qui stanno quelle di ogni PC con Windows.
        #[test]
        fn di_serie_solo_windows_e_programmi() {
            const DI_TUTTI: [&str; 11] = [
                "Windows", "Windows.old", "Program Files", "Program Files (x86)", "ProgramData", "AppData", "$Recycle.Bin", "System Volume Information",
                "Recovery", "$WINDOWS.~BT", "$Windows.~WS",
            ];
            for voce in da_variabili(|_| None) {
                let testo = voce.to_str().unwrap();
                let nome = testo.strip_prefix(r"C:\").or_else(|| testo.strip_prefix(r"*:\")).or_else(|| testo.strip_prefix(r"**\"));
                assert!(nome.is_some_and(|n| DI_TUTTI.contains(&n)), "{testo}");
            }
        }

        /// Un'esclusa della richiesta protegge quanto una cartella di sistema, comunque si provi ad arrivarci.
        #[test]
        fn esclusa_come_una_di_sistema() {
            const RISERVATA: &str = r"C:\Dati\Riservata";
            for (radice, da, a) in [
                (r"C:\Dati\Riservata", "-", "-"),
                (r"c:\dati\RISERVATA\sotto", "-", "-"),
                (r"C:\Dati\RISERV~1\sotto", r"C:\Dati\RISERV~1", r"\\?\C:\Dati\Riservata"), // nome corto 8.3
                (r"W:\sotto", r"W:\", r"\\?\C:\Dati\Riservata\"),                             // subst
                (r"C:\link", r"C:\link", r"\\?\C:\Dati\Riservata\sotto"),                    // giunzione che ci entra
                (r"C:\Dati\Riservata\fuori", r"C:\Dati\Riservata\fuori", r"\\?\D:\Altro"),   // giunzione che ne esce
                (r"D:\Altrove\sotto", RISERVATA, r"\\?\D:\Altrove"),                         // è lei una giunzione
            ] {
                let prova = |radici: &[&str], sistema: &[PathBuf], escluse: &[&str]| {
                    Perimetro::nuovo(&richiesta(radici, escluse), sistema, |_| true, porta(da, a), |_| Ok(false), ntfs)
                };
                rifiutata(prova(&[radice], &[RISERVATA.into()], &[]), radice);
                rifiutata(prova(&[radice], &[], &[RISERVATA]), radice);
                // Accanto a una buona, si legge solo quella.
                assert_eq!(prova(&[radice, r"E:\Foto"], &[], &[RISERVATA]).unwrap().radici(), [PathBuf::from(r"E:\Foto")]);
                // E percorrendo ciò che la contiene non ci si entra.
                for p in [prova(&[r"C:\", r"D:\"], &[RISERVATA.into()], &[]).unwrap(), prova(&[r"C:\", r"D:\"], &[], &[RISERVATA]).unwrap()] {
                    for no in [RISERVATA, r"C:\DATI\riservata\a\b", r"C:\Dati\Riservata.", r"C:\Dati\Riservata \x"] {
                        assert!(!p.cartella_ammessa(Path::new(no)), "{no}");
                    }
                    assert_eq!(p.cartella_ammessa(Path::new(r"D:\Altrove\x")), da != RISERVATA);
                    assert!(p.cartella_ammessa(Path::new(r"C:\Dati\Riservata2")));
                }
            }
        }

        /// Per nome, alla radice di ogni unità: anche un disco che viene da un altro PC.
        #[test]
        fn cartelle_di_sistema_su_ogni_unita() {
            let fisse = da_variabili(|_| None);
            let nuovo = |radice: &str| Perimetro::nuovo(&richiesta(&[radice], &[]), &fisse, |_| true, uguale, |_| Ok(false), ntfs);
            let tutto = nuovo(r"D:\").unwrap();
            for nome in [
                "Windows", "Windows.old", "Program Files", "Program Files (x86)", "ProgramData", "$Recycle.Bin", "System Volume Information", "Recovery",
                "$WINDOWS.~BT", "$Windows.~WS",
            ] {
                for unita in ["C", "d"] {
                    rifiutata(nuovo(&format!(r"{unita}:\{}\x", nome.to_uppercase())), nome);
                }
                assert!(!tutto.cartella_ammessa(&Path::new(r"D:\").join(nome)), "{nome}");
                assert!(tutto.cartella_ammessa(&Path::new(r"D:\Dati").join(nome)), "{nome}: solo alla radice");
            }
            for no in [r"D:\Utenti\Altro\AppData\Local", r"D:\AppData"] {
                rifiutata(nuovo(no), no);
                assert!(!tutto.cartella_ammessa(Path::new(no)), "{no}");
            }
            assert!(tutto.cartella_ammessa(Path::new(r"D:\Windows2")));
        }

        /// Un modello senza nome vieterebbe niente, o tutto: non si interpreta.
        #[test]
        fn modelli_malscritti() {
            for m in [
                r"**\", r"*:\", r"*:\a\b", r"**\a\b", r"**\*", r"*", r"C:\Users\*\AppData", r"**/AppData",
                // Nomi che nessun percorso valido può avere: il divieto non scatterebbe mai.
                r"*:\Windows ", r"*:\Recovery.", r"**\App/Data", r"**\App:Data", r"**\AppData?", "**\\App\nData", r"*:\NUL", r"**\com1.x",
            ] {
                rifiutata(Perimetro::nuovo(&richiesta(&[r"C:\Dati"], &[]), &[PathBuf::from(m)], |_| true, uguale, |_| Ok(false), ntfs), m);
            }
        }

        #[test]
        fn cartelle_di_sistema_dalle_variabili() {
            let tutte = da_variabili(|nome| Some(format!(r"E:\v_{nome}").into()));
            for c in [
                r"E:\v_SystemRoot", r"E:\v_ProgramFiles", r"E:\v_ProgramFiles(x86)", r"E:\v_ProgramData", r"E:\v_APPDATA", r"E:\v_LOCALAPPDATA", r"E:\v_USERPROFILE\AppData",
                r"C:\Windows",
            ] {
                rifiutata(Perimetro::nuovo(&richiesta(&[c], &[]), &tutte, |_| true, uguale, |_| Ok(false), ntfs), c);
            }
            // La propria AppData vale anche per dove porta.
            let spostata = porta(r"E:\v_USERPROFILE\AppData", r"\\?\D:\Roba");
            rifiutata(Perimetro::nuovo(&richiesta(&[r"D:\Roba\x"], &[]), &tutte, |_| true, spostata, |_| Ok(false), ntfs), "AppData spostata");
            assert_eq!(da_variabili(|_| Some("".into())), da_variabili(|_| None), "vuota come mancante");
            assert!(cartelle_di_sistema().contains(&PathBuf::from(r"C:\Windows")));
        }

        /// Giunzioni vere, in cartelle temporanee, con le funzioni vere di `sistema`.
        #[test]
        fn giunzioni_vere() {
            let t = tempfile::tempdir().unwrap();
            let (vietata, buona) = (t.path().join("vietata"), t.path().join("buona"));
            std::fs::create_dir_all(vietata.join("sotto")).unwrap();
            std::fs::create_dir_all(buona.join("privata")).unwrap();
            for (da, a) in [("a_vietata", &vietata), ("a_buona", &buona)] {
                crate::prove::giunzione(&t.path().join(da), a);
            }
            let testo = |c: &str| t.path().join(c).to_str().unwrap().to_owned();
            let nuovo = |radice: &str, escluse: &[&str]| {
                Perimetro::nuovo(&richiesta(&[&testo(radice)], escluse), std::slice::from_ref(&vietata), crate::sistema::unita_fissa, crate::sistema::percorso_risolto, crate::prove::esiste_sotto(t.path()), ntfs)
            };
            rifiutata(nuovo("a_vietata", &[]), "giunzione");
            rifiutata(nuovo(r"a_vietata\sotto", &[]), "attraverso una giunzione");
            // Verso un posto lecito passa, col percorso vero; l'esclusa scritta attraverso la giunzione vale.
            let p = nuovo("a_buona", &[&testo(r"a_buona\privata")]).unwrap();
            assert!(p.radici()[0].ends_with("buona"));
            assert!(!p.cartella_ammessa(&p.radici()[0].join("privata")));
            // Lo stesso per un'esclusa: ci si arriva da una giunzione, e niente da leggere vuol dire rifiuto.
            crate::prove::giunzione(&t.path().join("a_privata"), &buona.join("privata"));
            rifiutata(nuovo("a_privata", &[&testo(r"buona\privata")]), "esclusa attraverso una giunzione");
        }
    }
}
