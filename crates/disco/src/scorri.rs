//! Visita delle cartelle: elenca i file da confrontare, una cartella per volta, senza aprirne nessuno.
//!
//! Tutto ciò che serve di un file viene dall'elenco della sua cartella. Si salta, nel dubbio, ciò che
//! potrebbe portare altrove, scaricare dal cloud o cambiare mentre si legge.
//!
//! Pagine ufficiali, lette il 30/12/2026:
//! - `DirEntry::metadata` (https://doc.rust-lang.org/std/fs/struct.DirEntry.html): non segue i
//!   collegamenti, e su Windows non fa «extra system calls»: i dati sono quelli dell'elenco.
//! - `read_dir` (https://doc.rust-lang.org/std/fs/fn.read_dir.html): usa `FindFirstFileEx` e
//!   `FindNextFile`; «new errors may be encountered after an iterator is initially constructed».
//! - «File Attribute Constants» (https://learn.microsoft.com/en-us/windows/win32/fileio/file-attribute-constants):
//!   con `RECALL_ON_DATA_ACCESS` anche elencare una cartella fa scaricare qualcosa: «reading the file /
//!   enumerating the directory […] will cause at least some of the file/directory content to be
//!   fetched from a remote store».

use std::cell::OnceCell;
use std::ffi::OsString;
use std::fmt;
use std::fs::{self, DirEntry, Metadata};
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use disco_protocollo::{Contatori, Nuvola};

use crate::perimetro::{componenti, nome_semplice, risolto, Componenti, Perimetro};
use crate::sistema::{self, Reparse};

/// `FILE_ATTRIBUTE_REPARSE_POINT`: c'è un tag da guardare.
pub(crate) const PUNTO_DI_ANALISI: u32 = 0x400;

/// `FILE_ATTRIBUTE_HIDDEN` o `FILE_ATTRIBUTE_SYSTEM`.
const NASCOSTO: u32 = 0x2 | 0x4;

/// Quali file sono recenti: modificati da poco, possono essere ancora in lavorazione.
#[derive(Debug, Clone, Copy)]
pub struct Recenti {
    adesso: SystemTime,
    da_meno_di: Duration,
}

impl Recenti {
    /// `ore` di [`Richiesta::ore_recente`](disco_protocollo::Richiesta::ore_recente): almeno una.
    pub fn nuovi(adesso: SystemTime, ore: u32) -> Self {
        Self { adesso, da_meno_di: Duration::from_secs(u64::from(ore.max(1)) * 60 * 60) }
    }

    /// Le stesse, ma di almeno tante `ore`.
    pub fn almeno(self, ore: u32) -> Self {
        Self { da_meno_di: self.da_meno_di.max(Self::nuovi(self.adesso, ore).da_meno_di), ..self }
    }

    /// Anche una data nel futuro è recente: non dice quando il file è cambiato davvero.
    pub fn comprende(&self, modificato: SystemTime) -> bool {
        self.adesso.duration_since(modificato).map_or(true, |passato| passato < self.da_meno_di)
    }
}

/// Un file da confrontare. `Debug` non mostra il percorso.
pub struct Trovato {
    pub percorso: PathBuf,
    pub byte: u64,
    pub modificato: SystemTime,
    /// Se sta in una cartella sincronizzata nel cloud.
    pub nuvola: Nuvola,
    /// Nascosto o di sistema, per Windows: si confronta come gli altri, ma non è uno scaricato.
    pub nascosto: bool,
}

impl fmt::Debug for Trovato {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Trovato").field("byte", &self.byte).finish_non_exhaustive()
    }
}

/// Pausa e arresto del giro.
pub trait Controllo {
    /// In pausa attende; `false` = fermati. Si chiede per ogni cartella e per ogni voce: deve costare poco.
    fn prosegui(&self) -> bool;

    /// Come [`prosegui`](Self::prosegui), ma senza attendere: `None` = in pausa. Lo chiede chi tiene aperti un file o
    /// l'elenco di una cartella, per chiuderli prima di aspettare. Un controllo che può mettere in pausa lo deve scrivere.
    fn subito(&self) -> Option<bool> {
        Some(self.prosegui())
    }

    /// Avvisa che si sono appena letti tanti byte del contenuto di un file. Il file è ancora aperto: non attende.
    fn letti(&self, _byte: u64) {}
}

/// Ciò che si chiede al sistema su file e cartelle: nelle prove è finto.
pub trait Attributi {
    /// Gli attributi di Windows, dai dati dell'elenco della cartella.
    fn attributi(&self, m: &Metadata) -> u32;
    /// Il punto di analisi del file o della cartella stessa, senza seguirlo né leggerne il contenuto.
    fn reparse(&self, p: &Path) -> io::Result<Reparse>;
    /// Se la cartella sta sotto una radice sincronizzata nel cloud. Un errore = non si sa.
    fn sincronizzata(&self, cartella: &Path) -> io::Result<bool>;
}

/// Gli attributi del sistema vero. Fuori da Windows non ce ne sono: resta il solo collegamento simbolico.
pub struct AttributiVeri;

impl Attributi for AttributiVeri {
    #[cfg(windows)]
    fn attributi(&self, m: &Metadata) -> u32 {
        std::os::windows::fs::MetadataExt::file_attributes(m)
    }

    #[cfg(not(windows))]
    fn attributi(&self, _m: &Metadata) -> u32 {
        0
    }

    fn reparse(&self, p: &Path) -> io::Result<Reparse> {
        sistema::reparse_di(p)
    }

    fn sincronizzata(&self, cartella: &Path) -> io::Result<bool> {
        sistema::sincronizzata(cartella)
    }
}

/// Percorre le radici e passa a `cartella` i file da confrontare, una cartella per volta (quelle senza
/// file da confrontare non arrivano). `false` se `c` ha fermato la visita: la cartella a metà non si
/// consegna e non si conta.
///
/// Un repository git (con `.git`, o bare) si salta intero e non si conta, come giunzioni e collegamenti;
/// ma se con lui si salta una radice, quella va in `n.negati`. In `n.file` vanno i file consegnati, in
/// `n.cartelle` le cartelle consegnate, anche se vuote o senza file da confrontare: una il cui elenco si
/// rompe a metà vale per ciò che si è visto, e sta anche in `n.negati`. Una radice dentro un'altra non si
/// visita a parte: se quella più esterna non ci arriva (in mezzo c'è una cartella illeggibile), non si legge.
pub fn scorri(
    p: &Perimetro,
    a: &dyn Attributi,
    recenti: Recenti,
    c: &dyn Controllo,
    n: &mut Contatori,
    cartella: &mut dyn FnMut(&Path, Vec<Trovato>),
) -> bool {
    scorri_con(p, a, &OneDrive::del_sistema(), recenti, c, n, cartella) != Fine::Fermata
}

/// Com'è finita una visita.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Fine {
    Intera,
    /// Arrivata in fondo, ma una radice non si legge, o non risponde più: di ciò che contiene non si sa niente.
    RadicePersa,
    Fermata,
}

/// Come [`scorri`], con le cartelle di OneDrive già note: chi visita due volte le cerca una sola.
pub(crate) fn scorri_con(
    p: &Perimetro,
    a: &dyn Attributi,
    onedrive: &OneDrive,
    recenti: Recenti,
    c: &dyn Controllo,
    n: &mut Contatori,
    cartella: &mut dyn FnMut(&Path, Vec<Trovato>),
) -> Fine {
    Visita { perimetro: p, attributi: a, onedrive, elenco: &elenco_vero, recenti, controllo: c }.percorri(n, cartella)
}

/// Le cartelle di OneDrive, com'è scritta la variabile e per dove porta.
#[derive(Default)]
pub struct OneDrive(Vec<Componenti>);

impl OneDrive {
    pub fn del_sistema() -> Self {
        Self::da_variabili(|nome| std::env::var_os(nome), sistema::unita_fissa, sistema::percorso_risolto)
    }

    #[cfg(test)]
    pub(crate) fn nessuno() -> Self {
        Self(Vec::new())
    }

    fn da_variabili(
        variabile: impl Fn(&str) -> Option<OsString>,
        fissa: impl Fn(&Path) -> bool,
        risolvi: impl Fn(&Path) -> io::Result<PathBuf>,
    ) -> Self {
        let mut forme = Vec::new();
        for cartella in ["OneDrive", "OneDriveConsumer", "OneDriveCommercial"].into_iter().filter_map(variabile).map(PathBuf::from) {
            forme.extend(componenti(&cartella));
            // Risolvere un'unità di rete sveglierebbe chi sta in rete, e lì non si legge comunque.
            if fissa(&cartella) {
                forme.extend(risolvi(&cartella).ok().and_then(risolto).map(|(_, c)| c));
            }
        }
        Self(forme)
    }

    fn contiene(&self, cartella: &Path) -> bool {
        componenti(cartella).is_some_and(|c| self.0.iter().any(|o| c.starts_with(o)))
    }
}

type Voci = Box<dyn Iterator<Item = io::Result<DirEntry>>>;

fn elenco_vero(cartella: &Path) -> io::Result<Voci> {
    Ok(Box::new(fs::read_dir(cartella)?))
}

/// Com'è andata la lettura di una cartella.
enum Esame {
    /// I file da confrontare, le cartelle da visitare e i contatori aggiornati.
    Letta { file: Vec<Trovato>, sotto: Vec<PathBuf>, contatori: Contatori },
    /// Repository git o collegamento: niente di ciò che contiene.
    Saltata,
    /// Non si può leggere, non si può sapere cos'è, o adesso sta altrove.
    Negata,
    /// In pausa prima della fine: l'elenco è già chiuso, e quando si riprende si rilegge da capo.
    InPausa,
    Interrotta,
}

struct Visita<'a> {
    perimetro: &'a Perimetro,
    attributi: &'a dyn Attributi,
    onedrive: &'a OneDrive,
    elenco: &'a dyn Fn(&Path) -> io::Result<Voci>,
    recenti: Recenti,
    controllo: &'a dyn Controllo,
}

impl Visita<'_> {
    fn percorri(&self, n: &mut Contatori, consegna: &mut dyn FnMut(&Path, Vec<Trovato>)) -> Fine {
        let prima = n.negati;
        // Solo cartelle: i file restano in memoria quanto basta a consegnarli.
        let mut pila = self.partenze(n);
        let mut persa = n.negati > prima;
        while let Some(cartella) = pila.pop() {
            if !self.controllo.prosegui() {
                return Fine::Fermata;
            }
            let prima = n.negati;
            let esame = loop {
                match self.leggi(&cartella, *n) {
                    // Mentre si aspetta non è aperto niente: la persona può rinominare questa cartella e quelle sopra. Si rilegge
                    // una volta per ripresa: con pause più fitte di una lettura si finisce al primo intervallo abbastanza lungo.
                    Esame::InPausa if self.controllo.prosegui() => {}
                    esame => break esame,
                }
            };
            match esame {
                Esame::Letta { file, sotto, contatori } => {
                    *n = contatori;
                    n.cartelle += 1;
                    n.file += file.len() as u64;
                    pila.extend(sotto);
                    if !file.is_empty() {
                        consegna(&cartella, file);
                    }
                }
                // Una radice non sparisce in silenzio: né questa, né una che ci sta dentro.
                Esame::Saltata => n.negati += u64::from(self.perimetro.radici().iter().any(|r| r.starts_with(&cartella))),
                Esame::Negata => {
                    n.negati += 1;
                    persa |= self.perimetro.radici_esterne().any(|r| r == cartella);
                }
                Esame::Interrotta | Esame::InPausa => return Fine::Fermata,
            }
            // Qualcosa non si è letto: può essersi staccato il disco. Si guarda subito, perché potrebbe tornare.
            persa = persa || n.negati > prima && !self.radice_risponde(&cartella);
        }
        if persa { Fine::RadicePersa } else { Fine::Intera }
    }

    /// Se la radice che contiene la cartella c'è ancora.
    fn radice_risponde(&self, cartella: &Path) -> bool {
        self.perimetro.radici_esterne().filter(|r| cartella.starts_with(r)).all(|r| fs::symlink_metadata(r).is_ok())
    }

    /// Le radici da cui cominciare. Delle altre cartelle gli attributi li dà l'elenco di chi le contiene.
    fn partenze(&self, n: &mut Contatori) -> Vec<PathBuf> {
        let mut pila = Vec::new();
        for radice in self.perimetro.radici_esterne() {
            match fs::symlink_metadata(radice) {
                Ok(m) if sistema::solo_cloud(self.attributi.attributi(&m)) => n.solo_cloud += 1,
                Ok(_) => pila.push(radice.to_path_buf()),
                Err(_) => n.negati += 1,
            }
        }
        pila
    }

    /// Legge una cartella. `n` è una copia: vale solo se la cartella si legge fino in fondo.
    fn leggi(&self, cartella: &Path, mut n: Contatori) -> Esame {
        // Subito prima di leggerla, anche se l'elenco non la dava per collegamento: può essere cambiata.
        match self.attributi.reparse(cartella) {
            Ok(Reparse::Nessuno | Reparse::Cloud) => {}
            Ok(Reparse::Altro) => return Esame::Saltata,
            Ok(Reparse::Sconosciuto) | Err(_) => return Esame::Negata,
        }
        if !al_suo_posto(cartella) {
            return Esame::Negata;
        }
        let Ok(voci) = (self.elenco)(cartella) else { return Esame::Negata };
        // Si chiede una volta per cartella, e solo se c'è un file da consegnare: costa qualche decimo di millesimo di secondo.
        let nuvola = OnceCell::new();
        let (mut file, mut sotto) = (Vec::new(), Vec::new());
        // I pezzi di un repository bare visti finora, nell'ordine di `BARE`.
        let mut pezzi = [false; 3];
        for voce in voci {
            match self.controllo.subito() {
                Some(true) => {}
                Some(false) => return Esame::Interrotta,
                None => return Esame::InPausa,
            }
            let Ok(voce) = voce else {
                // L'elenco finisce qui: vale ciò che si è visto, purché col resto non sia un repository.
                if puo_esserci(&cartella.join(".git")) || BARE.iter().all(|pezzo| puo_esserci(&cartella.join(pezzo))) {
                    return Esame::Negata;
                }
                n.negati += 1;
                break;
            };
            let nome = voce.file_name();
            let Some(nome) = nome.to_str() else {
                n.nomi_illeggibili += 1;
                continue;
            };
            if nome.eq_ignore_ascii_case(".git") {
                return Esame::Saltata;
            }
            // `a.txt ` si aprirebbe come `a.txt`: sembrerebbero identici.
            if !nome_semplice(nome) {
                n.negati += 1;
                continue;
            }
            let Ok(dati) = voce.metadata() else {
                n.negati += 1;
                continue;
            };
            if let Some(i) = BARE.iter().position(|pezzo| nome.eq_ignore_ascii_case(pezzo)) {
                pezzi[i] |= if i == 0 { dati.is_file() } else { dati.is_dir() };
            }
            let attributi = self.attributi.attributi(&dati);
            let percorso = cartella.join(nome);
            if dati.is_dir() {
                if !self.perimetro.cartella_ammessa(&percorso) {
                    continue;
                }
                if sistema::solo_cloud(attributi) {
                    n.solo_cloud += 1;
                } else {
                    sotto.push(percorso);
                }
                continue;
            }
            // Collegamenti e giunzioni, che non sono né file né cartelle (gli altri punti di analisi
            // invece sì); su Unix anche tubi e simili.
            if !dati.is_file() {
                continue;
            }
            // Prima di tutto il resto: di un file solo nel cloud non si apre nemmeno il tag.
            if sistema::solo_cloud(attributi) {
                n.solo_cloud += 1;
                continue;
            }
            let Ok(modificato) = dati.modified() else {
                n.negati += 1;
                continue;
            };
            if self.recenti.comprende(modificato) {
                n.recenti += 1;
                continue;
            }
            if attributi & PUNTO_DI_ANALISI != 0 {
                match self.attributi.reparse(&percorso) {
                    Ok(Reparse::Nessuno | Reparse::Cloud) => {}
                    Ok(Reparse::Altro) => continue,
                    Ok(Reparse::Sconosciuto) | Err(_) => {
                        n.negati += 1;
                        continue;
                    }
                }
            }
            file.push(Trovato { percorso, byte: dati.len(), modificato, nuvola: *nuvola.get_or_init(|| nuvola_di(self.perimetro, self.onedrive, self.attributi, cartella)), nascosto: attributi & NASCOSTO != 0 });
        }
        if pezzi == [true; 3] {
            return Esame::Saltata;
        }
        Esame::Letta { file, sotto, contatori: n }
    }
}

/// Se i file della cartella, già risolta, stanno nel cloud. Le cartelle note valgono senza chiedere: le variabili
/// `OneDrive*` e quelle segnate a mano.
pub fn nuvola_di(p: &Perimetro, onedrive: &OneDrive, a: &dyn Attributi, cartella: &Path) -> Nuvola {
    if onedrive.contiene(cartella) || p.nel_cloud(cartella) {
        return Nuvola::Si;
    }
    match a.sincronizzata(cartella) {
        Ok(true) => Nuvola::Si,
        Ok(false) => Nuvola::No,
        Err(_) => Nuvola::NonSiSa,
    }
}

/// Un repository bare, senza `.git`, ha questo file e queste due cartelle.
const BARE: [&str; 3] = ["HEAD", "objects", "refs"];

/// Nel dubbio sì.
fn puo_esserci(p: &Path) -> bool {
    !matches!(sistema::esiste(p), Ok(false))
}

/// Se la cartella porta ancora dove dice il suo percorso, l'unico controllato dal perimetro. Mentre
/// aspettava, una di quelle sopra può essere diventata una giunzione: lei resta una cartella normale.
fn al_suo_posto(cartella: &Path) -> bool {
    let vera = fs::canonicalize(cartella).ok().and_then(risolto);
    vera.is_some_and(|(_, vera)| componenti(cartella) == Some(vera))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    use disco_protocollo::Richiesta;

    const DUE_GIORNI: Duration = Duration::from_secs(48 * 60 * 60);

    /// Così i file appena creati non sono recenti.
    fn fra_due_giorni() -> Recenti {
        Recenti::nuovi(SystemTime::now() + DUE_GIORNI, 24)
    }

    struct Finti<A, R>(A, R);

    impl<A: Fn(&Metadata) -> u32, R: Fn(&Path) -> io::Result<Reparse>> Attributi for Finti<A, R> {
        fn attributi(&self, m: &Metadata) -> u32 {
            self.0(m)
        }
        fn reparse(&self, p: &Path) -> io::Result<Reparse> {
            self.1(p)
        }
        fn sincronizzata(&self, _: &Path) -> io::Result<bool> {
            Ok(false)
        }
    }

    /// Risponde sì tante volte, poi no.
    struct Fino(Cell<u32>);

    impl Controllo for Fino {
        fn prosegui(&self) -> bool {
            let restano = self.0.get();
            self.0.set(restano.saturating_sub(1));
            restano > 0
        }
    }

    fn sempre() -> Fino {
        Fino(Cell::new(u32::MAX))
    }

    /// Fa una cosa alla domanda numero `n`, come se nel frattempo il giro fosse stato in pausa.
    struct AllaDomanda<F>(Cell<u32>, F);

    impl<F: Fn()> Controllo for AllaDomanda<F> {
        fn prosegui(&self) -> bool {
            self.0.set(self.0.get().wrapping_sub(1));
            if self.0.get() == 0 {
                self.1();
            }
            true
        }
    }

    /// Una radice che non si è letta si vede sempre.
    const RADICE_SALTATA: Contatori = Contatori { file: 0, cartelle: 0, solo_cloud: 0, negati: 1, recenti: 0, cambiati: 0, nomi_illeggibili: 0 };

    /// Una cartella temporanea con dentro `r`, la radice di quasi tutte le prove.
    struct Prova {
        t: tempfile::TempDir,
    }

    struct Fatta {
        finita: bool,
        persa: bool,
        n: Contatori,
        /// Relativi alla cartella temporanea, con `/`, in ordine.
        file: Vec<String>,
    }

    impl Prova {
        /// Crea i file indicati, ognuno col suo nome come contenuto; chi finisce con `/` è una cartella.
        fn nuova(voci: &[&str]) -> Self {
            let prova = Self { t: tempfile::tempdir().unwrap() };
            fs::create_dir(prova.dove("r")).unwrap();
            for voce in voci {
                let p = prova.dove(voce);
                if voce.ends_with('/') {
                    fs::create_dir_all(p).unwrap();
                } else {
                    fs::create_dir_all(p.parent().unwrap()).unwrap();
                    fs::write(p, voce).unwrap();
                }
            }
            prova
        }

        fn dove(&self, c: &str) -> PathBuf {
            // Per componenti: su Windows il perimetro rifiuta le barre dritte.
            c.split('/').filter(|s| !s.is_empty()).fold(self.t.path().to_path_buf(), |p, s| p.join(s))
        }

        fn perimetro(&self, radici: &[&str], escluse: &[&str], sistema: &[&str]) -> Perimetro {
            let testi = |c: &[&str]| c.iter().map(|c| self.dove(c).to_str().unwrap().to_owned()).collect();
            let r = Richiesta { radici: testi(radici), escluse: testi(escluse), dati: String::new(), minimo_byte: 0, cloud: vec![], parole_versione: vec![], ore_recente: 24, scaricati: vec![] };
            let sistema: Vec<PathBuf> = sistema.iter().map(|c| self.dove(c)).collect();
            Perimetro::nuovo(&r, &sistema, sistema::unita_fissa, sistema::percorso_risolto, crate::prove::esiste_sotto(self.t.path()), crate::prove::ntfs).unwrap()
        }

        /// Mai da `scorri`: guarderebbe le cartelle di OneDrive vere.
        fn con(&self, p: &Perimetro, a: &dyn Attributi, c: &dyn Controllo, elenco: &dyn Fn(&Path) -> io::Result<Voci>) -> Fatta {
            let base = sistema::percorso_risolto(self.t.path()).unwrap();
            let base = risolto(base).unwrap().0;
            let (mut n, mut file) = (Contatori::default(), Vec::new());
            let visita = Visita { perimetro: p, attributi: a, onedrive: &OneDrive(vec![]), elenco, recenti: fra_due_giorni(), controllo: c };
            let fine = visita.percorri(&mut n, &mut |cartella, trovati| {
                assert!(!trovati.is_empty());
                for t in trovati {
                    assert_eq!(t.percorso.parent(), Some(cartella));
                    file.push(t.percorso.strip_prefix(&base).unwrap().to_str().unwrap().replace('\\', "/"));
                }
            });
            file.sort();
            assert_eq!(n.file, file.len() as u64);
            Fatta { finita: fine != Fine::Fermata, persa: fine == Fine::RadicePersa, n, file }
        }

        fn visita(&self, a: &dyn Attributi) -> Fatta {
            self.con(&self.perimetro(&["r"], &[], &[]), a, &sempre(), &elenco_vero)
        }
    }

    fn si_chiama(p: &Path, nome: &str) -> bool {
        p.file_name().is_some_and(|n| n == nome)
    }

    #[test]
    fn trova_i_file_annidati() {
        let prova = Prova::nuova(&["r/a.txt", "r/uno/b.txt", "r/uno/due/c.txt", "r/uno/due/d.txt", "r/vuota/", "fuori.txt"]);
        let f = prova.visita(&AttributiVeri);
        assert!(f.finita);
        assert_eq!(f.file, ["r/a.txt", "r/uno/b.txt", "r/uno/due/c.txt", "r/uno/due/d.txt"]);
        assert_eq!(f.n, Contatori { file: 4, cartelle: 4, ..Default::default() });
    }

    #[test]
    fn dati_del_file() {
        let prova = Prova::nuova(&["r/a.txt"]);
        let p = prova.perimetro(&["r"], &[], &[]);
        let onedrive = OneDrive(vec![]);
        let visita = Visita { perimetro: &p, attributi: &AttributiVeri, onedrive: &onedrive, elenco: &elenco_vero, recenti: fra_due_giorni(), controllo: &sempre() };
        let mut trovati = Vec::new();
        assert_eq!(visita.percorri(&mut Contatori::default(), &mut |_, f| trovati.extend(f)), Fine::Intera);
        let [t] = &trovati[..] else { panic!("{}", trovati.len()) };
        assert_eq!(t.percorso, p.radici()[0].join("a.txt"));
        assert_eq!(t.byte, 7);
        assert_eq!(t.modificato, fs::metadata(&t.percorso).unwrap().modified().unwrap());
        assert_ne!(t.nuvola, Nuvola::Si);
    }

    #[test]
    fn escluse_e_di_sistema_sotto_la_radice() {
        let prova = Prova::nuova(&["r/a", "r/no/b", "r/no/sotto/c", "r/nota/d", "r/x/sistema/e", "r/x/f"]);
        let f = prova.con(&prova.perimetro(&["r"], &["r/no"], &["r/x/sistema"]), &AttributiVeri, &sempre(), &elenco_vero);
        assert_eq!(f.file, ["r/a", "r/nota/d", "r/x/f"]);
        // Una cartella vietata non è un errore.
        assert_eq!(f.n, Contatori { file: 3, cartelle: 3, ..Default::default() });
    }

    #[test]
    fn salta_repo_git() {
        let prova = Prova::nuova(&[
            "r/a", "r/repo/.git/config", "r/repo/-prima", "r/repo/zeta", "r/repo/-sotto/b", "r/repo/zsotto/c", // Cartella.
            "r/albero/.git", "r/albero/d", "r/albero/sotto/e", // File: worktree e moduli.
            "r/maiuscolo/.GIT/x", "r/maiuscolo/f", "r/quasi/.gitignore", "r/quasi/git/g",
        ]);
        let f = prova.visita(&AttributiVeri);
        assert_eq!(f.file, ["r/a", "r/quasi/.gitignore", "r/quasi/git/g"]);
        assert_eq!(f.n, Contatori { file: 3, cartelle: 3, ..Default::default() }, "un repository non lascia traccia nei contatori");
        // Anche se è la radice stessa.
        let f = prova.con(&prova.perimetro(&["r/repo"], &[], &[]), &AttributiVeri, &sempre(), &elenco_vero);
        assert_eq!((f.finita, f.n), (true, RADICE_SALTATA));
    }

    /// `.git` in fondo all'elenco: ciò che si è visto prima non esce e non si conta.
    #[test]
    fn git_visto_per_ultimo() {
        let prova = Prova::nuova(&["r/.git", "r/a", "r/bbb", "r/sotto/c"]);
        let elenco = |p: &Path| -> io::Result<Voci> {
            let mut voci: Vec<_> = fs::read_dir(p)?.collect();
            voci.sort_by_key(|v| v.as_ref().unwrap().file_name() == ".git");
            Ok(Box::new(voci.into_iter()))
        };
        let a = Finti(|m: &Metadata| if m.is_file() && m.len() == 5 { 0x1000 } else { 0 }, |_: &Path| Ok(Reparse::Nessuno));
        let f = prova.con(&prova.perimetro(&["r"], &[], &[]), &a, &sempre(), &elenco);
        assert_eq!((f.finita, f.n), (true, RADICE_SALTATA));
    }

    /// Un tag sconosciuto si salta come un collegamento, ma si conta.
    #[test]
    fn salta_altri_reparse() {
        let prova = Prova::nuova(&["r/a", "r/altrove/b", "r/altrove/sotto/c", "r/strano", "r/z/d"]);
        for (tag, negati) in [(Reparse::Altro, 0), (Reparse::Sconosciuto, 2)] {
            // Il tag si guarda anche sulle cartelle che l'elenco dà per normali.
            for attributi in [0, 0x400] {
                let a = Finti(|m: &Metadata| if m.is_dir() { attributi } else { 0x400 }, |p: &Path| {
                    Ok(if si_chiama(p, "altrove") || si_chiama(p, "strano") { tag } else { Reparse::Nessuno })
                });
                let f = prova.visita(&a);
                assert_eq!(f.file, ["r/a", "r/z/d"]);
                assert_eq!(f.n, Contatori { file: 2, cartelle: 2, negati, ..Default::default() }, "{tag:?}");
            }
            // Radice compresa, e quella si conta sempre.
            let f = prova.visita(&Finti(|_: &Metadata| 0, |p: &Path| Ok(if si_chiama(p, "r") { tag } else { Reparse::Nessuno })));
            assert_eq!((f.finita, f.n), (true, RADICE_SALTATA), "{tag:?}");
        }
    }

    #[test]
    fn salta_repo_bare() {
        let bare = |c: &str| ["HEAD", "objects/x", "refs/y", "config"].map(|v| format!("{c}/{v}"));
        let voci: Vec<String> = bare("r/nudo.git").into_iter().chain(bare("nudo2")).chain(["r/a".into(), "r/nudo.git/dentro/z".into()]).collect();
        let prova = Prova::nuova(&voci.iter().map(String::as_str).collect::<Vec<_>>());
        let f = prova.visita(&AttributiVeri);
        assert_eq!(f.file, ["r/a"]);
        assert_eq!(f.n, Contatori { file: 1, cartelle: 1, ..Default::default() }, "come un repository con `.git`");
        // Anche se è la radice, o se una radice ci sta dentro.
        for radici in [&["nudo2"][..], &["nudo2", "nudo2/refs"]] {
            let f = prova.con(&prova.perimetro(radici, &[], &[]), &AttributiVeri, &sempre(), &elenco_vero);
            assert_eq!((f.finita, f.n), (true, RADICE_SALTATA));
        }
        // Servono tutti e tre, e del tipo giusto.
        let prova = Prova::nuova(&[
            "r/1/objects/x", "r/1/refs/x", "r/2/HEAD", "r/2/refs/x", "r/3/HEAD", "r/3/objects/x", // Ne manca uno.
            "r/4/HEAD/x", "r/4/objects/x", "r/4/refs/x", "r/5/HEAD", "r/5/objects", "r/5/refs/x", "r/6/HEAD", "r/6/objects/x", "r/6/refs",
        ]);
        assert_eq!(prova.visita(&AttributiVeri).n.file, 15);
    }

    #[test]
    fn percorre_cartella_cloud() {
        let prova = Prova::nuova(&["r/a", "r/nuvola/b", "r/nuvola/sotto/c"]);
        let f = prova.visita(&Finti(|_: &Metadata| 0x400, |_: &Path| Ok(Reparse::Cloud)));
        assert_eq!(f.file, ["r/a", "r/nuvola/b", "r/nuvola/sotto/c"]);
        assert_eq!(f.n, Contatori { file: 3, cartelle: 3, ..Default::default() });
    }

    #[test]
    fn solo_cloud_contato_e_non_restituito() {
        let prova = Prova::nuova(&["r/a", "r/lontano", "r/sotto/b"]);
        // Per la dimensione: gli attributi non sanno il nome.
        for attributi in [0x1000, 0x4_0000, 0x40_0400] {
            let a = Finti(|m: &Metadata| if m.is_file() && m.len() == 9 { attributi } else { 0 }, |p: &Path| {
                assert!(p.is_dir(), "un file solo nel cloud non si apre, nemmeno per il tag");
                Ok(Reparse::Nessuno)
            });
            let f = prova.visita(&a);
            assert_eq!(f.file, ["r/a"], "{attributi:#x}");
            assert_eq!(f.n, Contatori { file: 1, cartelle: 2, solo_cloud: 2, ..Default::default() });
        }
    }

    /// Elencare una cartella che è solo nel cloud la scaricherebbe.
    #[test]
    fn cartella_solo_cloud_non_si_elenca() {
        let prova = Prova::nuova(&["r/a", "r/lontana/b"]);
        let radice = Cell::new(true);
        // La prima cartella chiesta è la radice.
        let a = Finti(|m: &Metadata| if m.is_dir() && !radice.replace(false) { 0x40_0400 } else { 0 }, |p: &Path| {
            assert!(!si_chiama(p, "lontana"));
            Ok(Reparse::Nessuno)
        });
        let f = prova.visita(&a);
        assert_eq!(f.file, ["r/a"]);
        assert_eq!(f.n, Contatori { file: 1, cartelle: 1, solo_cloud: 1, ..Default::default() });
        // Anche la radice.
        let f = prova.visita(&Finti(|_: &Metadata| 0x40_0400, |_: &Path| panic!("aperta")));
        assert_eq!((f.finita, f.n), (true, Contatori { solo_cloud: 1, ..Default::default() }));
    }

    /// Quanti file e quanti recenti, se fosse `adesso` tanto dopo (o prima) della data del file.
    fn a_distanza(ore: u32, sposta: impl Fn(SystemTime) -> SystemTime) -> (u64, u64) {
        let prova = Prova::nuova(&["r/a"]);
        let p = prova.perimetro(&["r"], &[], &[]);
        let adesso = sposta(fs::metadata(prova.dove("r/a")).unwrap().modified().unwrap());
        let mut n = Contatori::default();
        let onedrive = OneDrive(vec![]);
        let visita = Visita { perimetro: &p, attributi: &AttributiVeri, onedrive: &onedrive, elenco: &elenco_vero, recenti: Recenti::nuovi(adesso, ore), controllo: &sempre() };
        assert_eq!(visita.percorri(&mut n, &mut |_, _| {}), Fine::Intera);
        (n.file, n.recenti)
    }

    #[test]
    fn recente_escluso() {
        let ore = |n: u64| Duration::from_secs(n * 60 * 60);
        assert_eq!(a_distanza(24, |m| m + ore(23)), (0, 1));
        assert_eq!(a_distanza(24, |m| m + ore(25)), (1, 0));
        assert_eq!(a_distanza(24, |m| m + ore(24)), (1, 0));
        assert_eq!(a_distanza(24, |m| m + ore(24) - Duration::from_secs(1)), (0, 1));
    }

    #[test]
    fn ore_recente_minimo_uno() {
        let minuti = |n: u64| Duration::from_secs(n * 60);
        for ore in [0, 1] {
            assert_eq!(a_distanza(ore, |m| m + minuti(59)), (0, 1), "{ore}");
            assert_eq!(a_distanza(ore, |m| m + minuti(60)), (1, 0), "{ore}");
        }
        assert_eq!(a_distanza(48, |m| m + minuti(47 * 60)), (0, 1));
        assert_eq!(a_distanza(48, |m| m + minuti(48 * 60)), (1, 0));
        // Tutto è recente, e nessun conto trabocca.
        assert_eq!(a_distanza(u32::MAX, |m| m + 100 * DUE_GIORNI), (0, 1));
    }

    #[test]
    fn data_nel_futuro_e_recente() {
        assert_eq!(a_distanza(24, |m| m - Duration::from_secs(1)), (0, 1));
        assert_eq!(a_distanza(24, |m| m - 100 * DUE_GIORNI), (0, 1));
    }

    #[test]
    fn cartella_negata_non_ferma() {
        let prova = Prova::nuova(&["r/a/x", "r/chiusa/y", "r/chiusa/sotto/z", "r/zeta/w"]);
        let negato = || io::Error::from(io::ErrorKind::PermissionDenied);
        let attesi = Contatori { file: 2, cartelle: 3, negati: 1, ..Default::default() };
        // Non si legge il tag.
        let a = Finti(|_: &Metadata| 0x400, |p: &Path| if si_chiama(p, "chiusa") { Err(negato()) } else { Ok(Reparse::Nessuno) });
        let f = prova.visita(&a);
        assert_eq!((f.finita, f.n, &f.file[..]), (true, attesi, &["r/a/x".to_owned(), "r/zeta/w".to_owned()][..]));
        assert!(!f.persa, "la radice c'è");
        // Non si legge l'elenco.
        let elenco = |p: &Path| if si_chiama(p, "chiusa") { Err(negato()) } else { elenco_vero(p) };
        let f = prova.con(&prova.perimetro(&["r"], &[], &[]), &AttributiVeri, &sempre(), &elenco);
        assert_eq!((f.finita, f.n), (true, attesi));
    }

    #[test]
    fn tag_di_un_file_illeggibile() {
        let prova = Prova::nuova(&["r/a", "r/b"]);
        let a = Finti(|_: &Metadata| 0x400, |p: &Path| if si_chiama(p, "a") { Err(io::ErrorKind::PermissionDenied.into()) } else { Ok(Reparse::Nessuno) });
        let f = prova.visita(&a);
        assert_eq!(f.file, ["r/b"]);
        assert_eq!(f.n, Contatori { file: 1, cartelle: 1, negati: 1, ..Default::default() });
    }

    #[test]
    fn radice_sparita() {
        let prova = Prova::nuova(&["r/a", "s/b"]);
        let p = prova.perimetro(&["r", "s"], &[], &[]);
        fs::remove_dir_all(prova.dove("r")).unwrap();
        let f = prova.con(&p, &AttributiVeri, &sempre(), &elenco_vero);
        assert_eq!(f.file, ["s/b"]);
        assert_eq!((f.finita, f.persa, f.n), (true, true, Contatori { file: 1, cartelle: 1, negati: 1, ..Default::default() }));
        // C'è, ma non si legge.
        let chiusa = Finti(|_: &Metadata| 0, |p: &Path| if si_chiama(p, "s") { Err(io::ErrorKind::PermissionDenied.into()) } else { Ok(Reparse::Nessuno) });
        assert!(prova.con(&prova.perimetro(&["s"], &[], &[]), &chiusa, &sempre(), &elenco_vero).persa);
    }

    /// L'elenco si rompe dopo la prima voce, che non è `.git`.
    #[test]
    fn errore_a_meta_elenco() {
        let rotto = |p: &Path| -> io::Result<Voci> {
            if !si_chiama(p, "rotta") {
                return elenco_vero(p);
            }
            let mut voci: Vec<_> = fs::read_dir(p)?.collect();
            voci.sort_by_key(|v| v.as_ref().unwrap().file_name());
            let prima = voci.into_iter().find(|v| v.as_ref().unwrap().file_name() != ".git");
            Ok(Box::new(prima.into_iter().chain([Err(io::ErrorKind::Other.into())])))
        };
        let prova = Prova::nuova(&["r/a", "r/rotta/b", "r/rotta/c", "r/zeta/d"]);
        let f = prova.con(&prova.perimetro(&["r"], &[], &[]), &AttributiVeri, &sempre(), &rotto);
        assert_eq!(f.file, ["r/a", "r/rotta/b", "r/zeta/d"]);
        assert_eq!((f.finita, f.n), (true, Contatori { file: 3, cartelle: 3, negati: 1, ..Default::default() }));

        // Nella parte che manca c'era `.git`.
        let prova = Prova::nuova(&["r/a", "r/rotta/.git", "r/rotta/b", "r/zeta/d"]);
        let f = prova.con(&prova.perimetro(&["r"], &[], &[]), &AttributiVeri, &sempre(), &rotto);
        assert_eq!(f.file, ["r/a", "r/zeta/d"]);
        assert_eq!((f.finita, f.n), (true, Contatori { file: 2, cartelle: 2, negati: 1, ..Default::default() }));

        // O i pezzi di un repository bare.
        let prova = Prova::nuova(&["r/a", "r/rotta/HEAD", "r/rotta/branches/x", "r/rotta/objects/x", "r/rotta/refs/x", "r/zeta/d"]);
        let f = prova.con(&prova.perimetro(&["r"], &[], &[]), &AttributiVeri, &sempre(), &rotto);
        assert_eq!(f.file, ["r/a", "r/zeta/d"]);
        assert_eq!((f.finita, f.n), (true, Contatori { file: 2, cartelle: 2, negati: 1, ..Default::default() }));
    }

    #[test]
    fn ferma_a_meta() {
        let prova = Prova::nuova(&["r/1", "r/2", "r/3", "r/s/4", "r/s/5", "r/s/6"]);
        let p = prova.perimetro(&["r"], &[], &[]);
        // Una domanda per ognuna delle 2 cartelle e delle 7 voci. Fermata in ogni punto: solo cartelle intere.
        for si in 0..9 {
            let f = prova.con(&p, &AttributiVeri, &Fino(Cell::new(si)), &elenco_vero);
            assert!(!f.finita, "{si}");
            let cartelle = u64::from(si >= 5);
            assert_eq!(f.n, Contatori { file: 3 * cartelle, cartelle, ..Default::default() }, "{si}");
        }
        assert!(prova.con(&p, &AttributiVeri, &Fino(Cell::new(9)), &elenco_vero).finita);
    }

    /// In pausa a ogni domanda per cui `quando` è vera. `intanto` è ciò che succede mentre si aspetta, e dice se si riprende.
    struct Pause<Q, F> {
        domande: Cell<u32>,
        in_pausa: Cell<bool>,
        quando: Q,
        intanto: F,
    }

    impl<Q: Fn(u32) -> bool, F: Fn() -> bool> Controllo for Pause<Q, F> {
        fn prosegui(&self) -> bool {
            if !self.in_pausa.replace(false) && self.subito().is_some() {
                return true;
            }
            self.in_pausa.set(false);
            (self.intanto)()
        }

        fn subito(&self) -> Option<bool> {
            self.domande.set(self.domande.get() + 1);
            self.in_pausa.set((self.quando)(self.domande.get()));
            (!self.in_pausa.get()).then_some(true)
        }
    }

    fn pause<Q: Fn(u32) -> bool, F: Fn() -> bool>(quando: Q, intanto: F) -> Pause<Q, F> {
        Pause { domande: Cell::new(0), in_pausa: Cell::new(false), quando, intanto }
    }

    /// O32: mentre si aspetta, la cartella che si leggeva e quella che la contiene si rinominano, in qualunque punto si
    /// sia. Poi si rilegge da capo, e niente si conta due volte.
    #[test]
    fn in_pausa_la_cartella_si_lascia() {
        let prova = Prova::nuova(&["r/s/1", "r/s/2", "r/s/3", "r/s/lontano"]);
        let p = prova.perimetro(&["r"], &[], &[]);
        let a = Finti(|m: &Metadata| if m.is_file() && m.len() == 11 { 0x1000 } else { 0 }, |_: &Path| Ok(Reparse::Nessuno));
        // Due cartelle e cinque voci: sette domande.
        for quando in 1..=7 {
            let volte = Cell::new(0);
            let intanto = || {
                volte.set(volte.get() + 1);
                for (da, a) in [("r/s", "r/s2"), ("r", "r2")] {
                    fs::rename(prova.dove(da), prova.dove(a)).unwrap_or_else(|e| panic!("{da}, domanda {quando}: {e}"));
                    fs::rename(prova.dove(a), prova.dove(da)).unwrap();
                }
                true
            };
            let f = prova.con(&p, &a, &pause(|n| n == quando, intanto), &elenco_vero);
            assert_eq!((volte.get(), f.finita, f.persa), (1, true, false), "{quando}");
            assert_eq!(f.file, ["r/s/1", "r/s/2", "r/s/3"], "{quando}");
            assert_eq!(f.n, Contatori { file: 3, cartelle: 2, solo_cloud: 1, ..Default::default() }, "{quando}");
        }
    }

    /// Dopo l'attesa valgono gli stessi controlli di prima della lettura: ciò che si era già visto non esce.
    #[test]
    fn dopo_la_pausa_si_ricontrolla() {
        let sparita = |p: &Prova| fs::remove_dir_all(p.dove("r/s")).unwrap();
        let rinominata = |p: &Prova| fs::rename(p.dove("r/s"), p.dove("altrove")).unwrap();
        let giunzione = |p: &Prova| {
            fs::rename(p.dove("r/s"), p.dove("altrove")).unwrap();
            crate::prove::collega(&p.dove("r/s"), &p.dove("fuori"));
        };
        let piu_in_alto = |p: &Prova| {
            fs::rename(p.dove("r"), p.dove("altrove")).unwrap();
            crate::prove::collega(&p.dove("r"), &p.dove("fuori"));
        };
        let repository = |p: &Prova| fs::write(p.dove("r/s/.git"), "x").unwrap();
        // La cartella r è già consegnata; s conta fra i negati, salvo i collegamenti e i repository.
        type Cambia<'a> = &'a dyn Fn(&Prova);
        let casi: [(&str, Cambia, u64); 5] =
            [("sparita", &sparita, 1), ("rinominata", &rinominata, 1), ("giunzione", &giunzione, 0), ("più in alto", &piu_in_alto, 1), ("repository", &repository, 0)];
        for (caso, cambia, negati) in casi {
            let prova = Prova::nuova(&["r/s/1", "r/s/2", "fuori/1", "fuori/s/1"]);
            // r, la voce s, s, la prima voce, la seconda.
            let c = pause(|n| n == 5, || {
                cambia(&prova);
                true
            });
            let f = prova.con(&prova.perimetro(&["r"], &[], &[]), &AttributiVeri, &c, &elenco_vero);
            assert!(f.finita && f.file.is_empty(), "{caso}: {:?}", f.file);
            assert_eq!(f.n, Contatori { cartelle: 1, negati, ..Default::default() }, "{caso}");
            match caso {
                "giunzione" => crate::prove::scollega(&prova.dove("r/s")),
                "più in alto" => crate::prove::scollega(&prova.dove("r")),
                _ => {}
            }
            assert!(prova.dove("fuori/s/1").exists(), "{caso}");
        }
        // Una radice sparita si dice.
        let prova = Prova::nuova(&["r/1", "r/2"]);
        let c = pause(|n| n == 3, || fs::rename(prova.dove("r"), prova.dove("altrove")).map(|()| true).unwrap());
        let f = prova.con(&prova.perimetro(&["r"], &[], &[]), &AttributiVeri, &c, &elenco_vero);
        assert_eq!((f.finita, f.persa, f.n), (true, true, RADICE_SALTATA));
    }

    /// Una cartella che non si finisce mai fra una pausa e l'altra: si rilegge una volta per ogni ripresa, mai a vuoto, e
    /// intanto non esce niente. Finisce al primo intervallo abbastanza lungo, e «fermati» vale subito.
    #[test]
    fn pause_frequenti_su_una_cartella_grande() {
        let voci: Vec<String> = (0..40).map(|n| format!("r/{n}")).collect();
        let prova = Prova::nuova(&voci.iter().map(String::as_str).collect::<Vec<_>>());
        let p = prova.perimetro(&["r"], &[], &[]);
        for riprende in [true, false] {
            let (attese, letture) = (Cell::new(0), Cell::new(0));
            let c = pause(|n| attese.get() < 500 && n % 7 == 0, || {
                attese.set(attese.get() + 1);
                riprende || attese.get() < 500
            });
            let elenco = |cartella: &Path| {
                letture.set(letture.get() + 1);
                elenco_vero(cartella)
            };
            let f = prova.con(&p, &AttributiVeri, &c, &elenco);
            // Una lettura all'inizio e una per ripresa.
            assert_eq!((f.finita, attese.get(), letture.get()), (riprende, 500, 500 + u32::from(riprende)));
            let quante = u64::from(riprende);
            assert_eq!(f.n, Contatori { file: 40 * quante, cartelle: quante, ..Default::default() });
        }
    }

    /// Quanto dura la lettura che una pausa fa ricominciare: `cargo test tempo_di_una_cartella_grande -- --ignored --nocapture`.
    #[test]
    #[ignore = "misura: crea 50.000 file"]
    fn tempo_di_una_cartella_grande() {
        let prova = Prova::nuova(&[]);
        for n in 0..50_000 {
            fs::write(prova.dove("r").join(format!("{n}.txt")), "").unwrap();
        }
        let p = prova.perimetro(&["r"], &[], &[]);
        for _ in 0..3 {
            let da = std::time::Instant::now();
            let f = prova.con(&p, &AttributiVeri, &sempre(), &elenco_vero);
            assert_eq!(f.n.file, 50_000);
            println!("50.000 file in una cartella: {:?}", da.elapsed());
        }
    }

    #[test]
    fn radici_una_dentro_l_altra() {
        let prova = Prova::nuova(&["r/a", "r/s/b", "r/s/t/c", "r2/d"]);
        for radici in [&["r", "r/s", "r/s/t", "r2"][..], &["r2", "r/s/t", "r/s", "r"], &["r", "r2", "r", "r/s", "r/s"]] {
            let f = prova.con(&prova.perimetro(radici, &[], &[]), &AttributiVeri, &sempre(), &elenco_vero);
            assert_eq!(f.file, ["r/a", "r/s/b", "r/s/t/c", "r2/d"]);
            assert_eq!(f.n.cartelle, 4);
        }
    }

    /// Che cosa risponde Windows per ogni cartella, e quante volte glielo si è chiesto.
    struct Nuvole<F>(F, Cell<u32>);

    impl<F: Fn(&Path) -> io::Result<bool>> Attributi for Nuvole<F> {
        fn attributi(&self, _: &Metadata) -> u32 {
            0
        }
        fn reparse(&self, _: &Path) -> io::Result<Reparse> {
            Ok(Reparse::Nessuno)
        }
        fn sincronizzata(&self, cartella: &Path) -> io::Result<bool> {
            self.1.set(self.1.get() + 1);
            (self.0)(cartella)
        }
    }

    #[test]
    fn nuvola_tre_stati() {
        let prova = Prova::nuova(&["r/no/a", "r/no/b", "r/si/c", "r/boh/d", "r/segnata/e", "r/segnata/sotto/f", "r/variabile/g", "r/vuota/"]);
        let r = Richiesta {
            radici: vec![prova.dove("r").to_str().unwrap().into()],
            escluse: vec![],
            dati: String::new(),
            minimo_byte: 0,
            cloud: vec![prova.dove("r/segnata").to_str().unwrap().into()],
            parole_versione: vec![],
            ore_recente: 24,
            scaricati: vec![],
        };
        let p = Perimetro::nuovo(&r, &[], sistema::unita_fissa, sistema::percorso_risolto, |_| Ok(false), crate::prove::ntfs).unwrap();
        let a = Nuvole(
            |c: &Path| {
                assert!(!c.ancestors().any(|c| si_chiama(c, "segnata") || si_chiama(c, "variabile")), "già nota: non si chiede");
                if si_chiama(c, "boh") { Err(io::ErrorKind::PermissionDenied.into()) } else { Ok(si_chiama(c, "si")) }
            },
            Cell::new(0),
        );
        let onedrive = OneDrive(vec![componenti(&p.radici()[0].join("variabile")).unwrap()]);
        let visita = Visita { perimetro: &p, attributi: &a, onedrive: &onedrive, elenco: &elenco_vero, recenti: fra_due_giorni(), controllo: &sempre() };
        let mut viste = Vec::new();
        let fine = visita.percorri(&mut Contatori::default(), &mut |_, file| {
            viste.extend(file.iter().map(|t| (t.percorso.file_name().unwrap().to_str().unwrap().to_owned(), t.nuvola)));
        });
        assert_eq!(fine, Fine::Intera);
        viste.sort_by(|a, b| a.0.cmp(&b.0));
        let attese = [Nuvola::No, Nuvola::No, Nuvola::Si, Nuvola::NonSiSa, Nuvola::Si, Nuvola::Si, Nuvola::Si];
        assert_eq!(viste, ["a", "b", "c", "d", "e", "f", "g"].map(str::to_owned).into_iter().zip(attese).collect::<Vec<_>>());
        assert_eq!(a.1.get(), 3, "una volta per cartella, e non per quelle senza file");
    }

    #[test]
    fn onedrive_da_ogni_variabile() {
        let prova = Prova::nuova(&["Nuvola/Foto/", "Nuvola2/"]);
        let nuvola = prova.dove("Nuvola");
        let vera = risolto(sistema::percorso_risolto(&nuvola).unwrap()).unwrap().0;
        for nome in ["OneDrive", "OneDriveConsumer", "OneDriveCommercial"] {
            let o = OneDrive::da_variabili(|n| (n == nome).then(|| nuvola.clone().into()), |_| true, sistema::percorso_risolto);
            assert!(o.contiene(&vera) && o.contiene(&vera.join("Foto")), "{nome}");
            assert!(!o.contiene(vera.parent().unwrap()) && !o.contiene(&vera.with_file_name("Nuvola2")));
        }
        // Se non si risolve vale com'è scritta, senza distinguere le maiuscole.
        let o = OneDrive::da_variabili(|_| Some(nuvola.clone().into()), |_| true, |_| Err(io::ErrorKind::NotFound.into()));
        assert!(o.contiene(&nuvola.with_file_name("NUVOLA").join("x")));
        // Su un'unità di rete non si va a guardare.
        OneDrive::da_variabili(|_| Some(nuvola.clone().into()), |_| false, |_| panic!("risolta"));
        // Mancante o vuota: niente è di OneDrive.
        for valore in [None, Some(OsString::new())] {
            let o = OneDrive::da_variabili(|_| valore.clone(), |p| !p.as_os_str().is_empty(), sistema::percorso_risolto);
            assert!(!o.contiene(&vera));
        }
    }

    /// `scorri` con le variabili d'ambiente vere, ma di un processo a parte e su cartelle temporanee.
    #[test]
    fn scorri_segna_onedrive() {
        const FIGLIO: &str = "DISCO_PROVA_ONEDRIVE";
        if let Some(radice) = std::env::var_os(FIGLIO) {
            let r = Richiesta { radici: vec![radice.into_string().unwrap()], escluse: vec![], dati: String::new(), minimo_byte: 0, cloud: vec![], parole_versione: vec![], ore_recente: 24, scaricati: vec![] };
            let p = Perimetro::nuovo(&r, &[], sistema::unita_fissa, sistema::percorso_risolto, |_| Ok(false), crate::prove::ntfs).unwrap();
            let (mut n, mut visti) = (Contatori::default(), Vec::new());
            assert!(scorri(&p, &AttributiVeri, fra_due_giorni(), &sempre(), &mut n, &mut |_, file| {
                visti.extend(file.iter().map(|t| (t.percorso.file_name().unwrap().to_str().unwrap().to_owned(), t.nuvola == Nuvola::Si)));
            }));
            visti.sort();
            assert_eq!(visti, [("casa".to_owned(), true), ("fuori".to_owned(), false), ("lavoro".to_owned(), true)]);
            assert_eq!(n, Contatori { file: 3, cartelle: 4, ..Default::default() });
            return;
        }
        let prova = Prova::nuova(&["r/uno/casa", "r/due/sotto/lavoro", "r/fuori"]);
        let esito = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "scorri::tests::scorri_segna_onedrive"])
            .env(FIGLIO, prova.dove("r"))
            .env("OneDrive", prova.dove("r/uno"))
            .env("OneDriveCommercial", prova.dove("r/due"))
            .env_remove("OneDriveConsumer")
            .output()
            .unwrap();
        let testo = String::from_utf8_lossy(&esito.stdout);
        assert!(esito.status.success() && testo.contains("1 passed"), "{testo}");
    }

    #[test]
    fn debug_senza_percorsi() {
        let t = Trovato { percorso: "segreto.pdf".into(), byte: 7351, modificato: SystemTime::UNIX_EPOCH, nuvola: Nuvola::Si, nascosto: false };
        for testo in [format!("{t:?}"), format!("{t:#?}")] {
            assert!(!testo.contains("segreto") && testo.contains("7351"), "{testo}");
        }
    }

    /// Non su macOS: APFS rifiuta i nomi che non sono UTF-8.
    #[cfg(any(windows, target_os = "linux"))]
    #[test]
    fn nome_non_unicode() {
        #[cfg(windows)]
        let nome: OsString = std::os::windows::ffi::OsStringExt::from_wide(&[0x61, 0xD800]);
        #[cfg(not(windows))]
        let nome: OsString = std::os::unix::ffi::OsStringExt::from_vec(vec![0x61, 0xFF]);
        let prova = Prova::nuova(&["r/a", "r/b"]);
        fs::write(prova.dove("r").join(nome), "x").unwrap();
        let f = prova.visita(&AttributiVeri);
        assert_eq!(f.file, ["r/a", "r/b"]);
        assert_eq!(f.n, Contatori { file: 2, cartelle: 1, nomi_illeggibili: 1, ..Default::default() });
    }

    #[cfg(unix)]
    #[test]
    fn collegamenti_simbolici_non_seguiti() {
        use std::os::unix::fs::symlink;
        let prova = Prova::nuova(&["r/a", "r/s/b", "fuori/c"]);
        symlink(prova.dove("fuori"), prova.dove("r/cartella")).unwrap();
        symlink(prova.dove("fuori/c"), prova.dove("r/file")).unwrap();
        symlink(prova.dove("r"), prova.dove("r/s/giro")).unwrap();
        symlink(prova.dove("manca"), prova.dove("r/rotto")).unwrap();
        let f = prova.visita(&AttributiVeri);
        assert_eq!(f.file, ["r/a", "r/s/b"]);
        assert_eq!(f.n, Contatori { file: 2, cartelle: 2, ..Default::default() });
    }

    #[cfg(windows)]
    #[test]
    fn giunzione_vera_non_seguita() {
        let prova = Prova::nuova(&["r/a", "r/s/b", "fuori/c"]);
        let (porta, giro) = (prova.dove("r/porta"), prova.dove("r/s/giro"));
        crate::prove::giunzione(&porta, &prova.dove("fuori"));
        crate::prove::giunzione(&giro, &prova.dove("r"));
        // Le riconosce già l'elenco: non si aprono nemmeno per il tag.
        let a = Finti(|m: &Metadata| AttributiVeri.attributi(m), |p: &Path| {
            assert!(!si_chiama(p, "porta") && !si_chiama(p, "giro"));
            AttributiVeri.reparse(p)
        });
        let f = prova.visita(&a);
        assert!(f.finita);
        assert_eq!(f.file, ["r/a", "r/s/b"]);
        assert_eq!(f.n, Contatori { file: 2, cartelle: 2, ..Default::default() });
        // Si toglie la giunzione, non ciò a cui porta.
        for g in [porta, giro] {
            fs::remove_dir(g).unwrap();
        }
        assert!(prova.dove("fuori/c").exists() && prova.dove("r/a").exists());
    }

    /// Una cartella già letta diventa un collegamento mentre le sue sottocartelle aspettano: quelle sono
    /// ancora cartelle normali, ma adesso stanno altrove.
    #[test]
    fn collegamento_messo_piu_in_alto() {
        let prova = Prova::nuova(&["r/s/x/b", "fuori/x/c", "fuori/x/y/d"]);
        let (s, fuori) = (prova.dove("r/s"), prova.dove("fuori"));
        let scambia = || {
            fs::remove_dir_all(&s).unwrap();
            crate::prove::collega(&s, &fuori);
        };
        // r, la voce s, s, la voce x: alla quinta domanda tocca a x.
        let f = prova.con(&prova.perimetro(&["r"], &[], &[]), &AttributiVeri, &AllaDomanda(Cell::new(5), scambia), &elenco_vero);
        assert!(f.file.is_empty(), "letta attraverso il collegamento");
        assert_eq!((f.finita, f.n), (true, Contatori { cartelle: 2, negati: 1, ..Default::default() }));
        crate::prove::scollega(&s);
        assert!(prova.dove("fuori/x/c").exists());
    }

    /// Fuori da Windows `*` e gli altri caratteri vietati lì sono nomi come gli altri.
    #[cfg(unix)]
    #[test]
    fn nomi_leciti_solo_su_unix() {
        let prova = Prova::nuova(&["r/a*b", "r/c: d /e?"]);
        let f = prova.visita(&AttributiVeri);
        assert_eq!(f.file, ["r/a*b", "r/c: d /e?"]);
        assert_eq!(f.n, Contatori { file: 2, cartelle: 2, ..Default::default() });
    }

    /// Una cartella letta come normale e poi scambiata con una giunzione, prima che venga il suo turno.
    #[cfg(windows)]
    #[test]
    fn giunzione_messa_durante_la_visita() {
        let prova = Prova::nuova(&["r/s/b", "fuori/c"]);
        let (s, fuori) = (prova.dove("r/s"), prova.dove("fuori"));
        let elenco = |p: &Path| -> io::Result<Voci> {
            assert!(si_chiama(p, "r"), "letta attraverso la giunzione");
            let voci: Vec<_> = fs::read_dir(p)?.collect();
            fs::remove_dir_all(&s)?;
            crate::prove::giunzione(&s, &fuori);
            Ok(Box::new(voci.into_iter()))
        };
        let f = prova.con(&prova.perimetro(&["r"], &[], &[]), &AttributiVeri, &sempre(), &elenco);
        assert_eq!((f.finita, f.n), (true, Contatori { cartelle: 1, ..Default::default() }));
        fs::remove_dir(&s).unwrap();
        assert!(prova.dove("fuori/c").exists());
    }

    /// Nomi che Windows aprirebbe come altri: `a.txt ` e `a.txt` sembrerebbero lo stesso file.
    #[cfg(windows)]
    #[test]
    fn nomi_che_windows_cambia() {
        let prova = Prova::nuova(&["r/a.txt", "r/s/b"]);
        let verbatim = sistema::percorso_risolto(&prova.dove("r")).unwrap();
        fs::write(verbatim.join("a.txt "), "x").unwrap();
        fs::create_dir(verbatim.join("s.")).unwrap();
        fs::write(verbatim.join("s.").join("c"), "x").unwrap();
        assert_eq!(fs::read_dir(&verbatim).unwrap().count(), 4);
        let f = prova.visita(&AttributiVeri);
        assert_eq!(f.file, ["r/a.txt", "r/s/b"]);
        assert_eq!(f.n, Contatori { file: 2, cartelle: 2, negati: 2, ..Default::default() });
    }

    /// Un attributo vero, letto dall'elenco della cartella: `attrib` sa mettere solo «non in linea».
    #[cfg(windows)]
    #[test]
    fn attributo_vero_non_in_linea() {
        let prova = Prova::nuova(&["r/a", "r/lontano"]);
        assert!(std::process::Command::new("attrib").arg("+O").arg(prova.dove("r/lontano")).status().unwrap().success());
        let f = prova.visita(&AttributiVeri);
        assert_eq!(f.file, ["r/a"]);
        assert_eq!(f.n, Contatori { file: 1, cartelle: 1, solo_cloud: 1, ..Default::default() });
    }
}
