//! Le proposte dell'agente disco: che cosa suggerire alla persona, da ciò che ha visto il motore.
//!
//! Tutto puro, tranne la lettura e il salvataggio di [`Risposte`]: ciò che si sa dei dischi e l'ora arrivano da chi chiama.
//! Una proposta non fa niente. Dopo il sì `disco-azioni` ricontrolla tutto: qui si evita solo di chiedere cose che poi
//! rifiuterebbe, e ogni dubbio toglie il file dalle proposte.
//!
//! Un file sta in una proposta sola, con questa precedenza: [`Genere::Installer`], [`Genere::Doppioni`], [`Genere::Sposta`],
//! [`Genere::Versioni`]. Chi è in una di «Più tardi» resta riservato a quella, perché tornerà; dopo un «No» può passare alle
//! altre, che fanno un'altra domanda.

use std::cmp::Reverse;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt;
use std::fs;
use std::io;
use std::path::Path;

use casa_core::config::{leggi_riprovando, scrivi_atomico};
use disco::perimetro::{componenti, risolto};
use disco_protocollo::azioni::Prova;
use disco_protocollo::{Esito, Gruppo, Nuvola, VoceFile, ORE_RECENTE};
use gestione_protocollo::testo_pulito;
use ring::digest;
use serde::{Deserialize, Serialize};

use super::config::{presente, tieni_copia, Categoria, ConfigDisco};
use super::registro::SALTO;
use super::{CartellaNota, Sistema};

const FILE: &str = "disco-risposte.json";
/// Le copie di un file delle risposte che non si capisce.
const ROTTO: &str = "disco-risposte.json.rotto";
const VERSIONE: u32 = 1;

const GIORNO: i64 = 24 * 3600;
/// Quanto aspetta «Più tardi».
const PIU_TARDI: i64 = 7 * GIORNO;
/// Dopo dodici mesi un «No» si dimentica.
const TENUTA: i64 = 366 * GIORNO;
/// Quante proposte si mostrano per volta.
const MASSIME: usize = 10;
/// Quanti caratteri di un nome si mostrano.
const NOME_MASSIMO: usize = 80;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Genere {
    /// Nel Cestino: il programma è già installato, alla stessa versione o a una più nuova.
    Installer,
    /// Nel Cestino tutte le copie meno una.
    Doppioni,
    /// In una cartella dello stesso disco.
    Sposta,
    /// Solo da guardare: non ha azioni.
    Versioni,
}

#[derive(Clone, PartialEq, Eq)]
pub struct Proposta {
    /// Indica proprio questi file e ciò che se ne vuole fare: se cambia qualcosa cambia anche lei, e un sì dato a ciò che si
    /// vedeva prima non vale. Resta uguale da un giro all'altro. È un'impronta: non se ne ricava nessun nome.
    pub chiave: String,
    pub genere: Genere,
    pub file: Vec<Prova>,
    /// Solo per i doppioni: quale resta, di serie. Mai uno di `nel_cloud`.
    pub tieni: Option<usize>,
    /// Quali stanno nel cloud, o non si sa: restano sempre dove sono, e non si possono scegliere.
    pub nel_cloud: Vec<usize>,
    /// Solo per gli spostamenti.
    pub dove: Option<Arrivo>,
    /// Installer e doppioni: quanto spazio si libera, vuotando il Cestino. Gli altri: quanto pesano i file.
    pub byte: u64,
}

/// Dove si spostano i file.
#[derive(Clone, PartialEq, Eq)]
pub struct Arrivo {
    /// L'`id` della destinazione.
    pub destinazione: String,
    /// La cartella intera, con la sottocartella della categoria. Può non esserci ancora.
    pub cartella: String,
}

/// Un programma installato, come si dichiara a Windows.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Programma {
    pub nome: String,
    pub versione: String,
}

/// Ciò che si sa di questo PC adesso.
#[derive(Clone, Default)]
pub struct Intorno {
    /// La lettera di ogni unità e quanto spazio è libero, in percento. Una che manca vale come una con spazio.
    pub libero: Vec<(char, u8)>,
    /// Download e Desktop, per dove portano: da lì si toglie per primo. `None` se anche di una sola non si sa.
    pub di_passaggio: Option<[String; 2]>,
    /// Gli `id` delle destinazioni che ci sono davvero ([`presente`](super::config::presente)).
    pub presenti: Vec<String>,
}

impl Intorno {
    /// Ciò che non arriva da chi chiama. Interroga i dischi: fuori dal thread dell'interfaccia.
    pub fn di(c: &ConfigDisco, s: &dyn Sistema, libero: Vec<(char, u8)>) -> Self {
        let dove = |quale| s.nota(quale).and_then(|p| risolto((s.luoghi().risolvi)(&p).ok()?)).and_then(|(p, _)| p.to_str().map(str::to_owned));
        Self {
            libero,
            di_passaggio: dove(CartellaNota::Download).zip(dove(CartellaNota::Desktop)).map(|(a, b)| [a, b]),
            presenti: c.destinazioni.iter().filter(|d| presente(d, s)).map(|d| d.id.clone()).collect(),
        }
    }
}

impl fmt::Debug for Proposta {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Proposta")
            .field("genere", &self.genere)
            .field("file", &self.file.len())
            .field("tieni", &self.tieni)
            .field("nel_cloud", &self.nel_cloud)
            .field("byte", &self.byte)
            .finish_non_exhaustive()
    }
}

impl fmt::Debug for Arrivo {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Arrivo")
    }
}

impl fmt::Debug for Programma {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Programma")
    }
}

impl fmt::Debug for Intorno {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Intorno").field("libero", &self.libero).field("presenti", &self.presenti.len()).finish_non_exhaustive()
    }
}

/// Che cosa ha risposto la persona, quando non è un sì.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Risposta {
    /// Finché il file non cambia, e al più per dodici mesi.
    No,
    /// Fino a quell'ora, in secondi Unix.
    PiuTardi { fino: i64 },
}

impl Risposta {
    /// «Più tardi», detto adesso.
    pub fn piu_tardi(ora: i64) -> Self {
        Self::PiuTardi { fino: ora.saturating_add(PIU_TARDI) }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
struct Data {
    /// Quando ha risposto.
    quando: i64,
    risposta: Risposta,
}

impl Data {
    fn vale(&self, ora: i64) -> bool {
        match self.risposta {
            Risposta::No => ora.saturating_sub(self.quando) < TENUTA,
            // Molto più lontana di com'è nata vuol dire che l'orologio era sbagliato: se no nasconderebbe per anni.
            Risposta::PiuTardi { fino } => ora < fino && fino.saturating_sub(ora) <= PIU_TARDI + GIORNO,
        }
    }
}

/// Le risposte date, file per file: così un file in più in un gruppo non fa tornare quelli a cui si è già detto no.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Risposte {
    /// Per [`segno`].
    date: BTreeMap<String, Data>,
    /// Se si sa che cosa c'era sul disco: se no, salvando si aggiunge.
    lette: bool,
}

/// Ciò che c'è in `disco-risposte.json`. Nessun nome né percorso.
#[derive(Serialize, Deserialize)]
struct SulDisco {
    versione: u32,
    risposte: BTreeMap<String, Data>,
}

impl fmt::Debug for Risposte {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Risposte").field("date", &self.date.len()).finish()
    }
}

impl Risposte {
    /// Legge quelle salvate in `dati`, la cartella di [`cartella_dati`](super::cartella_dati), senza le scadute. Se il file manca
    /// o non si legge si riparte senza: al più si richiede qualcosa. Non scrive niente. Se il file è bloccato aspetta fino a
    /// mezzo secondo: va chiamata fuori dal thread dell'interfaccia.
    pub fn leggi(dati: &Path, ora: i64) -> Self {
        let letto = leggi_riprovando(|| fs::read(dati.join(FILE)));
        let lette = letto.is_ok();
        let mut date = letto.ok().flatten().and_then(|b| capisci(&b)).unwrap_or_default();
        // Come nel registro: un orologio sbagliato farebbe sembrare scaduto tutto. Si pulisce solo qui, prima di ogni risposta
        // nuova, che avrebbe la data di quell'orologio.
        let ultima = date.values().map(|d| d.quando).max().unwrap_or(ora);
        if (ultima..=ultima.saturating_add(SALTO)).contains(&ora) {
            date.retain(|_, d| d.vale(ora));
        }
        Self { date, lette }
    }

    /// Ricorda la risposta a tutti i file di una proposta.
    pub fn rispondi(&mut self, p: &Proposta, risposta: Risposta, ora: i64) {
        self.date.extend(p.file.iter().map(|f| (segno(p.genere, f), Data { quando: ora, risposta })));
    }

    /// Le salva. Se leggendo il file era bloccato, ciò che c'è sul disco e qui manca resta; di un file che non si capisce tiene
    /// prima una copia. Con un errore il file resta com'era, e le risposte valgono finché isola è aperta. Un solo thread per
    /// volta, e fuori da quello dell'interfaccia: aspetta il disco, e un file bloccato fino a mezzo secondo.
    pub fn salva(&mut self, dati: &Path) -> io::Result<()> {
        if let Some(byte) = leggi_riprovando(|| fs::read(dati.join(FILE)))? {
            match capisci(&byte) {
                Some(_) if self.lette => {}
                Some(altre) => altre.into_iter().for_each(|(s, d)| _ = self.date.entry(s).or_insert(d)),
                None => tieni_copia(dati, ROTTO, &byte)?,
            }
        }
        let json = serde_json::to_vec(&SulDisco { versione: VERSIONE, risposte: self.date.clone() }).map_err(|_| io::ErrorKind::InvalidData)?;
        scrivi_atomico(&dati.join(FILE), &json)?;
        self.lette = true;
        Ok(())
    }

    fn a(&self, genere: Genere, f: &Prova, ora: i64) -> Option<Risposta> {
        if self.date.is_empty() {
            return None;
        }
        self.date.get(&segno(genere, f)).filter(|d| d.vale(ora)).map(|d| d.risposta)
    }
}

fn capisci(byte: &[u8]) -> Option<BTreeMap<String, Data>> {
    serde_json::from_slice(byte).ok().filter(|s: &SulDisco| s.versione == VERSIONE).map(|s| s.risposte)
}

/// Un'impronta di più pezzi, ognuno con la sua lunghezza.
struct Impronta(digest::Context);

impl Impronta {
    fn nuova(genere: Genere) -> Self {
        let mut i = Self(digest::Context::new(&digest::SHA256));
        i.metti(match genere {
            Genere::Installer => b"installer",
            Genere::Doppioni => b"doppioni",
            Genere::Sposta => b"sposta",
            Genere::Versioni => b"versioni",
        });
        i
    }

    fn metti(&mut self, pezzo: &[u8]) {
        self.0.update(&(pezzo.len() as u64).to_le_bytes());
        self.0.update(pezzo);
    }

    /// Il contenuto: l'impronta se c'è, se no dimensione e data.
    fn contenuto(&mut self, f: &Prova) {
        match &f.impronta {
            Some(i) => self.metti(i.as_bytes()),
            None => {
                self.metti(&f.byte.to_le_bytes());
                self.metti(&f.modificato.to_le_bytes());
            }
        }
    }

    fn testo(self) -> String {
        self.0.finish().as_ref().iter().map(|b| format!("{b:02x}")).collect()
    }
}

/// Come si ricorda la risposta a un file, ovunque stia: finché il contenuto è quello, se c'è l'impronta; se no finché sono quelle
/// la dimensione e la data. Il motore non dà l'impronta degli scaricati: due con la stessa dimensione e la stessa data al
/// secondo condividono la risposta. Al più si propone un file di meno.
fn segno(genere: Genere, f: &Prova) -> String {
    let mut i = Impronta::nuova(genere);
    i.contenuto(f);
    i.testo()
}

impl Proposta {
    fn nuova(genere: Genere, voci: &[&VoceFile], tieni: Option<usize>, dove: Option<Arrivo>) -> Self {
        let file: Vec<Prova> = voci.iter().map(|v| prova(v)).collect();
        let nel_cloud: Vec<usize> = (0..voci.len()).filter(|i| voci[*i].nuvola != Nuvola::No).collect();
        let conta = |i: &usize| genere != Genere::Doppioni || Some(*i) != tieni && !nel_cloud.contains(i);
        let byte = (0..voci.len()).filter(conta).fold(0u64, |somma, i| somma.saturating_add(voci[i].byte));
        let mut ordine: Vec<usize> = (0..file.len()).collect();
        ordine.sort_by(|a, b| file[*a].percorso.cmp(&file[*b].percorso));
        let mut impronta = Impronta::nuova(genere);
        for i in ordine {
            impronta.metti(file[i].percorso.as_bytes());
            impronta.contenuto(&file[i]);
            impronta.metti(&[u8::from(Some(i) == tieni), u8::from(nel_cloud.contains(&i))]);
        }
        if let Some(d) = &dove {
            impronta.metti(d.cartella.as_bytes());
        }
        Self { chiave: impronta.testo(), genere, file, tieni, nel_cloud, dove, byte }
    }

    /// Se toglie qualcosa da una di queste unità. Spostare sullo stesso disco non libera niente.
    fn libera(&self, piene: &HashSet<char>) -> bool {
        let tolto = |i: usize| Some(i) != self.tieni && !self.nel_cloud.contains(&i);
        matches!(self.genere, Genere::Installer | Genere::Doppioni)
            && self.file.iter().enumerate().any(|(i, f)| tolto(i) && lettera(&f.percorso).is_some_and(|l| piene.contains(&l)))
    }
}

fn prova(v: &VoceFile) -> Prova {
    Prova { percorso: v.percorso.clone(), byte: v.byte, modificato: v.modificato, impronta: v.impronta.clone() }
}

fn lettera(percorso: &str) -> Option<char> {
    percorso.split_once(':').and_then(|(l, _)| l.parse().ok()).map(|l: char| l.to_ascii_uppercase())
}

/// Che cosa proporre, dalla più utile: con un'unità sotto la soglia di spazio prima chi ne libera lì, poi per peso. Al più
/// dieci; le versioni, che non hanno azioni, solo nei posti che restano. `installati` sono i programmi di questo PC, vuoto se
/// non si sa; `ora` è in secondi Unix.
pub fn proposte(e: &Esito, c: &ConfigDisco, r: &Risposte, installati: &[Programma], ora: i64, intorno: &Intorno) -> Vec<Proposta> {
    let mut giro = Giro { r, ora, presi: HashSet::new() };
    let mut tutte: Vec<Proposta> = giro.installer(e, installati).into_iter().collect();
    let passaggio: Vec<_> = intorno.di_passaggio.iter().flatten().filter_map(|p| componenti(Path::new(p))).collect();
    tutte.extend(e.doppioni.iter().filter_map(|g| giro.doppioni(g, &passaggio)));
    tutte.extend(giro.sposta(e, c, intorno));
    tutte.extend(e.versioni.iter().filter_map(|g| giro.versioni(g)));
    let piene = intorno.libero.iter().filter(|(_, percento)| *percento < c.soglie.spazio_percento).map(|(l, _)| l.to_ascii_uppercase()).collect();
    tutte.sort_by_cached_key(|p| (p.genere == Genere::Versioni, Reverse(p.libera(&piene)), Reverse(p.byte), p.genere, p.chiave.clone()));
    tutte.truncate(MASSIME);
    tutte
}

/// Una raccolta di proposte, che si ricorda chi è già in una.
struct Giro<'a> {
    r: &'a Risposte,
    ora: i64,
    /// I percorsi dei file già in una proposta, anche se poi non si mostra.
    presi: HashSet<&'a str>,
}

impl<'a> Giro<'a> {
    /// Se è libero, e fermo da almeno 24 ore. Una data nel futuro non dice quando è cambiato.
    fn libero(&self, v: &VoceFile) -> bool {
        self.ora.saturating_sub(v.modificato) >= i64::from(ORE_RECENTE) * 3600 && !self.presi.contains(v.percorso.as_str())
    }

    fn riserva(&mut self, voci: &[&'a VoceFile]) {
        self.presi.extend(voci.iter().map(|v| v.percorso.as_str()));
    }

    /// I file fuori dal cloud a cui per questo genere non si è già risposto. Quelli di «Più tardi» si riservano.
    fn da_chiedere(&mut self, genere: Genere, voci: Vec<&'a VoceFile>) -> Vec<&'a VoceFile> {
        let mut restano = Vec::new();
        for v in voci {
            match self.r.a(genere, &prova(v), self.ora) {
                None => restano.push(v),
                Some(Risposta::No) => {}
                Some(Risposta::PiuTardi { .. }) => self.riserva(&[v]),
            }
        }
        self.riserva(&restano);
        restano
    }

    /// I file liberi di un gruppo, ognuno una volta sola. `None` se ne resta meno di due, o se si è già risposto a tutti.
    fn gruppo(&mut self, genere: Genere, g: &'a Gruppo) -> Option<Vec<&'a VoceFile>> {
        let mut visti = HashSet::new();
        let voci: Vec<&VoceFile> = g.file.iter().filter(|v| self.libero(v) && visti.insert(v.percorso.as_str())).collect();
        if voci.len() < 2 {
            return None;
        }
        let risposte: Option<Vec<Risposta>> = voci.iter().map(|v| self.r.a(genere, &prova(v), self.ora)).collect();
        if let Some(date) = risposte {
            if date.iter().any(|r| *r != Risposta::No) {
                self.riserva(&voci);
            }
            return None;
        }
        Some(voci)
    }

    fn installer(&mut self, e: &'a Esito, installati: &[Programma]) -> Option<Proposta> {
        let mut noti: HashMap<String, Vec<Vec<&str>>> = HashMap::new();
        for p in installati {
            noti.entry(uguale(&p.nome)).or_default().extend(parti(&p.versione));
        }
        let superato = |nome: &str, versione: &str| {
            let (Some(versioni), Some(sua)) = (noti.get(&uguale(nome)), parti(versione)) else { return false };
            versioni.iter().any(|v| confronta(v, &sua).is_ge())
        };
        let voci = e.scaricati.iter().filter(|s| self.libero(&s.file) && s.file.nuvola == Nuvola::No && estensione(&s.file.percorso) == "exe");
        let voci = voci.filter(|s| s.installer.as_ref().is_some_and(|i| superato(&i.nome, &i.versione))).map(|s| &s.file).collect();
        let voci = self.da_chiedere(Genere::Installer, voci);
        (!voci.is_empty()).then(|| Proposta::nuova(Genere::Installer, &voci, None, None))
    }

    fn doppioni(&mut self, g: &'a Gruppo, passaggio: &[Vec<String>]) -> Option<Proposta> {
        // Tutti con la stessa impronta: se ne manca una non si sa che sono uguali.
        let primo = g.file.first()?;
        primo.impronta.as_ref()?;
        if g.file.iter().any(|v| (&v.impronta, v.byte) != (&primo.impronta, primo.byte)) {
            return None;
        }
        let mut voci = self.gruppo(Genere::Doppioni, g)?;
        // Sempre nello stesso ordine: chi sceglie quale tenere ne indica il posto.
        voci.sort_by(|a, b| a.percorso.cmp(&b.percorso));
        let sul_pc: Vec<usize> = (0..voci.len()).filter(|i| voci[*i].nuvola == Nuvola::No).collect();
        // Una sola fuori dal cloud non si toglie: quella nel cloud può sparire anche da un altro dispositivo.
        if sul_pc.len() < 2 {
            return None;
        }
        let di_passaggio = |p: &str| !passaggio.is_empty() && componenti(Path::new(p)).is_none_or(|c| passaggio.iter().any(|d| c.starts_with(d)));
        let tieni = sul_pc.into_iter().min_by_key(|i| {
            let p = voci[*i].percorso.as_str();
            (di_passaggio(p), p.chars().count(), p)
        });
        self.riserva(&voci);
        Some(Proposta::nuova(Genere::Doppioni, &voci, tieni, None))
    }

    /// Gli scaricati, una proposta per categoria.
    fn sposta(&mut self, e: &'a Esito, c: &ConfigDisco, intorno: &Intorno) -> Vec<Proposta> {
        let mut per_estensione: HashMap<String, usize> = HashMap::new();
        for (i, categoria) in c.categorie.iter().enumerate() {
            for est in &categoria.estensioni {
                per_estensione.entry(est.to_lowercase()).or_insert(i);
            }
        }
        let altro = c.categorie.iter().position(|c| c.estensioni.is_empty());
        let arrivi: Vec<Option<Verso>> = c.categorie.iter().map(|categoria| Verso::di(categoria, c, intorno)).collect();
        let mut gruppi: Vec<Vec<&VoceFile>> = vec![Vec::new(); arrivi.len()];
        for v in e.scaricati.iter().map(|s| &s.file).filter(|v| v.nuvola == Nuvola::No && self.libero(v)) {
            let Some(i) = per_estensione.get(&estensione(&v.percorso)).copied().or(altro) else { continue };
            if arrivi[i].as_ref().is_some_and(|a| a.va_bene(&v.percorso)) {
                gruppi[i].push(v);
            }
        }
        let mut fatte = Vec::new();
        for (voci, verso) in gruppi.into_iter().zip(arrivi) {
            let voci = self.da_chiedere(Genere::Sposta, voci);
            if let (false, Some(verso)) = (voci.is_empty(), verso) {
                fatte.push(Proposta::nuova(Genere::Sposta, &voci, None, Some(verso.arrivo)));
            }
        }
        fatte
    }

    /// Nell'ordine del motore: il più recente è il primo.
    fn versioni(&mut self, g: &'a Gruppo) -> Option<Proposta> {
        let voci = self.gruppo(Genere::Versioni, g)?;
        self.riserva(&voci);
        Some(Proposta::nuova(Genere::Versioni, &voci, None, None))
    }
}

/// Dove va una categoria.
struct Verso {
    arrivo: Arrivo,
    /// La destinazione, divisa in componenti. La prima è l'unità.
    base: Vec<String>,
}

impl Verso {
    /// `None` se non ha una destinazione, o se non c'è davvero.
    fn di(categoria: &Categoria, c: &ConfigDisco, intorno: &Intorno) -> Option<Self> {
        let id = categoria.destinazione.as_ref()?;
        let d = c.destinazioni.iter().find(|d| d.id == *id && intorno.presenti.contains(id))?;
        let base = componenti(Path::new(&d.percorso))?;
        // `join` con un testo vuoto aggiungerebbe una barra.
        let cartella = if categoria.sotto.is_empty() { d.percorso.clone() } else { Path::new(&d.percorso).join(&categoria.sotto).to_str()?.to_owned() };
        Some(Self { arrivo: Arrivo { destinazione: id.clone(), cartella }, base })
    }

    /// Se il file è sullo stesso volume e non è già lì. Basta la lettera: un disco montato in una cartella lo rifiutano già il
    /// motore, `presente` e `disco-azioni`.
    fn va_bene(&self, percorso: &str) -> bool {
        componenti(Path::new(percorso)).is_some_and(|c| c.first() == self.base.first() && !c.starts_with(&self.base))
    }
}

/// Le altre destinazioni in cui si può spostare tutta una proposta, per una volta: ci sono davvero, stanno sullo stesso volume,
/// e nessun file è già lì.
pub fn mete(p: &Proposta, c: &ConfigDisco, intorno: &Intorno) -> Vec<Arrivo> {
    let verso = |d: &super::config::Destinazione| {
        let base = componenti(Path::new(&d.percorso)).filter(|_| intorno.presenti.contains(&d.id))?;
        Some(Verso { arrivo: Arrivo { destinazione: d.id.clone(), cartella: d.percorso.clone() }, base })
    };
    let buona = |v: &Verso| p.genere == Genere::Sposta && p.dove.as_ref() != Some(&v.arrivo) && p.file.iter().all(|f| v.va_bene(&f.percorso));
    c.destinazioni.iter().filter_map(verso).filter(buona).map(|v| v.arrivo).collect()
}

/// Minuscola e senza punto; vuota se non c'è.
fn estensione(percorso: &str) -> String {
    Path::new(percorso).extension().and_then(|e| e.to_str()).unwrap_or_default().to_lowercase()
}

/// Due nomi di programma sono lo stesso solo se cambiano le maiuscole o gli spazi ai lati.
fn uguale(nome: &str) -> String {
    nome.trim().to_lowercase()
}

/// Le parti numeriche di una versione, senza gli zeri che non contano. `None` se c'è altro, o solo zeri, che è ciò che resta
/// scritto quando chi fa il programma non mette la versione: non si può confrontare.
fn parti(versione: &str) -> Option<Vec<&str>> {
    let parte = |p: &str| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit());
    let mut parti: Vec<&str> = versione.trim().split('.').collect();
    if !parti.iter().all(|p| parte(p)) {
        return None;
    }
    parti.iter_mut().for_each(|p| *p = p.trim_start_matches('0'));
    while parti.last().is_some_and(|p| p.is_empty()) {
        parti.pop();
    }
    (!parti.is_empty()).then_some(parti)
}

/// Come numeri, di qualunque lunghezza.
fn confronta(a: &[&str], b: &[&str]) -> std::cmp::Ordering {
    let come_numeri = |v: &[&str]| v.iter().map(|p| (p.len(), (*p).to_owned())).collect::<Vec<_>>();
    come_numeri(a).cmp(&come_numeri(b))
}

/// Caratteri che si vedono come uno spazio e per Unicode non lo sono: Braille vuoto, riempitivi Hangul, nota vuota.
const VUOTI: [char; 6] = ['\u{2800}', '\u{3164}', '\u{FFA0}', '\u{115F}', '\u{1160}', '\u{1D159}'];

/// Un nome su una riga, senza i caratteri che cambiano come si legge; intero.
pub fn pulisci(nome: &str) -> String {
    // Anche i segni deprecati e quelli delle note a margine, che `testo_pulito` lascia.
    let nome: String = nome.chars().filter(|c| !matches!(c, '\u{206A}'..='\u{206F}' | '\u{FFF9}'..='\u{FFFB}')).collect();
    let nome = testo_pulito(&nome.replace(VUOTI, " "));
    if nome.is_empty() { "(nome illeggibile)".into() } else { nome }
}

/// Il nome di un file da mostrare, dal suo percorso: su una riga, senza i caratteri che cambiano come si legge, e accorciato in
/// mezzo se è lungo. L'estensione è sempre quella vera. Per agire si usa il percorso, mai questo.
pub fn nome_a_schermo(p: &str) -> String {
    let nome = pulisci(p.rsplit('\\').next().unwrap_or(p));
    let caratteri: Vec<char> = nome.chars().collect();
    if caratteri.len() <= NOME_MASSIMO {
        return nome;
    }
    let estensione = caratteri.iter().rev().position(|c| *c == '.').map_or(0, |n| n + 1);
    let coda = (NOME_MASSIMO / 2 - 1).max(estensione.min(NOME_MASSIMO - 20));
    let testa = NOME_MASSIMO - 1 - coda;
    caratteri[..testa].iter().chain(&['…']).chain(&caratteri[caratteri.len() - coda..]).collect()
}

/// Una quantità di byte da leggere: «1,8 GB», «96 MB». A passi di 1024 come Esplora file, con un decimale sotto il dieci.
pub fn quanto(byte: u64) -> String {
    if byte < 1024 {
        return format!("{byte} byte");
    }
    let mut unita = 1024u128;
    let mut nomi = ["KB", "MB", "GB", "TB", "PB", "EB"].into_iter();
    let mut nome = nomi.next().unwrap_or_default();
    loop {
        // Prima si arrotonda: 1023,9 MB è 1 GB, e 9,96 è 10.
        let decimi = (u128::from(byte) * 10 + unita / 2) / unita;
        let interi = (u128::from(byte) + unita / 2) / unita;
        if interi >= 1024 {
            if let Some(dopo) = nomi.next() {
                (nome, unita) = (dopo, unita * 1024);
                continue;
            }
        }
        return if decimi < 100 && !decimi.is_multiple_of(10) { format!("{},{} {nome}", decimi / 10, decimi % 10) } else { format!("{interi} {nome}") };
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::super::config::Destinazione;
    use super::super::prove::{nomi, Banco};
    use super::*;
    use casa_core::config::Extra;
    use disco_protocollo::{Installer, Scaricato};

    const ORA: i64 = 1_800_000_000;
    const MB: u64 = 1024 * 1024;

    fn voce(percorso: &str, byte: u64) -> VoceFile {
        VoceFile { percorso: percorso.into(), byte, modificato: ORA - 30 * GIORNO, nuvola: Nuvola::No, impronta: None }
    }

    /// Copie uguali; `sha` dice il contenuto.
    fn copie(sha: &str, byte: u64, dove: &[&str]) -> Gruppo {
        let file = dove.iter().map(|p| VoceFile { impronta: Some(sha.into()), ..voce(p, byte) }).collect();
        Gruppo { file, byte_recuperabili: 0 }
    }

    fn versioni(dove: &[(&str, u64)]) -> Gruppo {
        Gruppo { file: dove.iter().map(|(p, byte)| voce(p, *byte)).collect(), byte_recuperabili: 0 }
    }

    fn scaricato(nome: &str, byte: u64) -> Scaricato {
        Scaricato { file: voce(&format!(r"C:\scaricati\{nome}"), byte), sito: None, installer: None }
    }

    fn installer(nome: &str, byte: u64, programma: &str, versione: &str) -> Scaricato {
        Scaricato { installer: Some(Installer { nome: programma.into(), versione: versione.into() }), ..scaricato(nome, byte) }
    }

    fn programma(nome: &str, versione: &str) -> Programma {
        Programma { nome: nome.into(), versione: versione.into() }
    }

    /// Documenti in `C:\archivio\Carte`, il resto in `C:\archivio`.
    fn config() -> ConfigDisco {
        let mut c = ConfigDisco::di_serie(&Banco::nuovo());
        c.destinazioni = vec![Destinazione { id: "uno".into(), nome: "Archivio".into(), percorso: r"C:\archivio".into(), volume: "v".into(), extra: Extra::new() }];
        for categoria in &mut c.categorie {
            categoria.destinazione = Some("uno".into());
        }
        c.categorie[0].sotto = "Carte".into();
        c
    }

    fn intorno() -> Intorno {
        Intorno { libero: vec![('C', 60), ('D', 60)], di_passaggio: Some([r"C:\scaricati".into(), r"C:\scrivania".into()]), presenti: vec!["uno".into()] }
    }

    fn fai(e: &Esito, r: &Risposte) -> Vec<Proposta> {
        proposte(e, &config(), r, &[programma("Attrezzo", "3.10")], ORA, &intorno())
    }

    fn nuove(e: &Esito) -> Vec<Proposta> {
        fai(e, &Risposte::default())
    }

    fn percorsi(p: &Proposta) -> Vec<&str> {
        p.file.iter().map(|f| f.percorso.as_str()).collect()
    }

    fn generi(p: &[Proposta]) -> Vec<Genere> {
        p.iter().map(|p| p.genere).collect()
    }

    fn doppione(dove: &[&str]) -> Esito {
        Esito { doppioni: vec![copie("aa", MB, dove)], ..Default::default() }
    }

    /// La sola proposta, e quale file tiene.
    #[track_caller]
    fn tenuto(e: &Esito, i: &Intorno) -> String {
        let p = proposte(e, &config(), &Risposte::default(), &[], ORA, i);
        assert_eq!(generi(&p), [Genere::Doppioni]);
        p[0].file[p[0].tieni.unwrap()].percorso.clone()
    }

    fn tutto() -> Esito {
        Esito {
            doppioni: vec![copie("aa", 5 * MB, &[r"C:\carte\a.bin", r"C:\scrivania\a.bin"])],
            versioni: vec![versioni(&[(r"C:\carte\relazione def.docx", 7), (r"C:\carte\relazione.docx", 5)])],
            scaricati: vec![installer("attrezzo.exe", 9 * MB, "Attrezzo", "3.9"), scaricato("ricetta.pdf", 3 * MB)],
            ..Default::default()
        }
    }

    #[test]
    fn una_per_genere() {
        let p = nuove(&tutto());
        assert_eq!(generi(&p), [Genere::Installer, Genere::Doppioni, Genere::Sposta, Genere::Versioni]);
        assert_eq!(p.iter().map(|p| p.byte).collect::<Vec<_>>(), [9 * MB, 5 * MB, 3 * MB, 12]);
        assert_eq!(p.iter().map(|p| p.tieni.is_some()).collect::<Vec<_>>(), [false, true, false, false]);
        assert_eq!(p[2].dove, Some(Arrivo { destinazione: "uno".into(), cartella: r"C:\archivio\Carte".into() }));
        assert_eq!(p.iter().filter(|p| p.dove.is_some()).count(), 1);
        assert!(nuove(&Esito::default()).is_empty());
    }

    #[test]
    fn no_finche_non_cambia() {
        let mut e = tutto();
        let mut r = Risposte::default();
        for p in fai(&e, &r) {
            r.rispondi(&p, Risposta::No, ORA);
        }
        // Dopo un no il file può passare a un'altra domanda, una volta per genere.
        let dopo = fai(&e, &r);
        assert_eq!((generi(&dopo), percorsi(&dopo[0])), (vec![Genere::Sposta], vec![r"C:\scaricati\attrezzo.exe"]));
        r.rispondi(&dopo[0], Risposta::No, ORA);
        assert_eq!(fai(&e, &r), []);
        // Un file in più non fa tornare quelli già rifiutati.
        e.scaricati.push(scaricato("nuovo.pdf", 1));
        let p = fai(&e, &r);
        assert_eq!((p.len(), percorsi(&p[0])), (1, vec![r"C:\scaricati\nuovo.pdf"]));
        r.rispondi(&p[0], Risposta::No, ORA);
        // Cambiati: dimensione o data, e si richiede solo per quelli.
        e.scaricati[1].file.byte += 1;
        assert_eq!(fai(&e, &r).iter().map(percorsi).collect::<Vec<_>>(), [[r"C:\scaricati\ricetta.pdf"]]);
        e.scaricati[1].file.byte -= 1;
        e.versioni[0].file[0].modificato += 1;
        assert_eq!(generi(&fai(&e, &r)), [Genere::Versioni]);
        assert_eq!(fai(&e, &r)[0].file.len(), 2);
    }

    /// Conta il contenuto: una terza copia non fa richiedere, un contenuto nuovo sì.
    #[test]
    fn no_ai_doppioni() {
        let mut r = Risposte::default();
        let e = doppione(&[r"C:\a\x", r"C:\b\x"]);
        r.rispondi(&fai(&e, &r)[0], Risposta::No, ORA);
        assert_eq!(fai(&doppione(&[r"C:\a\x", r"C:\b\x", r"C:\c\x"]), &r), []);
        assert_eq!(fai(&doppione(&[r"C:\c\x", r"C:\d\y"]), &r), []);
        let altro = Esito { doppioni: vec![copie("bb", MB, &[r"C:\a\x", r"C:\b\x"])], ..Default::default() };
        assert_eq!(fai(&altro, &r).len(), 1);
    }

    #[test]
    fn piu_tardi_sette_giorni() {
        let mut r = Risposte::default();
        let mut e = tutto();
        for p in fai(&e, &r) {
            r.rispondi(&p, Risposta::piu_tardi(ORA), ORA);
        }
        // L'installer resta riservato: non passa fra quelli da spostare.
        assert_eq!(fai(&e, &r), []);
        let fra = |tempo: i64| proposte(&e, &config(), &r, &[programma("Attrezzo", "3.10")], ORA + tempo, &intorno()).len();
        assert_eq!([fra(7 * GIORNO - 1), fra(7 * GIORNO)], [0, 4]);
        // Un orologio appena indietro non fa richiedere; uno che era avanti di anni non nasconde per anni.
        assert_eq!([fra(-60), fra(-2 * GIORNO)], [0, 4]);
        // Chi è nei doppioni rimandati non si sposta e non si toglie da un'altra parte.
        e.scaricati.push(Scaricato { file: VoceFile { impronta: None, ..e.doppioni[0].file[1].clone() }, sito: None, installer: None });
        assert_eq!(fai(&e, &r), []);
    }

    #[test]
    fn installer_versione_uguale_o_piu_nuova() {
        let proposto = |installata: &str, file: &str| {
            let e = Esito { scaricati: vec![installer("a.exe", 1, "Attrezzo", file)], ..Default::default() };
            generi(&proposte(&e, &config(), &Risposte::default(), &[programma("Attrezzo", installata)], ORA, &intorno())) == [Genere::Installer]
        };
        for (installata, file) in [("3.10", "3.9"), ("3.10", "3.10.0"), ("3.10.0.0", "3.10"), ("3.9", "3.9"), ("4", "3.99.1"), (" 1.02 ", "1.2"), ("1.99999999999999999999999", "1.99999999999999999999998")] {
            assert!(proposto(installata, file), "{installata} {file}");
        }
        for (installata, file) in [("3.9", "3.10"), ("3.10", "3.10.1"), ("1.99999999999999999999998", "1.99999999999999999999999")] {
            assert!(!proposto(installata, file), "{installata} {file}");
        }
        // Non si possono confrontare, da una parte o dall'altra, nemmeno se sono uguali.
        for strana in ["3.10-beta", "v3.10", "3,10", "", "3..1", ".3", "3.", "3 10", "٣", "0", "0.0", "0.0.0.0", "00"] {
            assert!(!proposto(strana, "1") && !proposto("99", strana) && !proposto(strana, strana), "{strana}");
        }
        // Due programmi con lo stesso nome: ne basta uno.
        let e = Esito { scaricati: vec![installer("a.exe", 1, "Attrezzo", "2")], ..Default::default() };
        let due = |a, b| generi(&proposte(&e, &config(), &Risposte::default(), &[programma("Attrezzo", a), programma("attrezzo", b)], ORA, &intorno()));
        assert_eq!([due("1", "2"), due("strana", "3"), due("1", "1.9")], [[Genere::Installer], [Genere::Installer], [Genere::Sposta]]);
    }

    #[test]
    fn nome_simile_non_basta() {
        let genere = |nome: &str| nuove(&Esito { scaricati: vec![installer("a.exe", 1, nome, "1")], ..Default::default() })[0].genere;
        for nome in ["Attrezzo", "ATTREZZO", "  attrezzo "] {
            assert_eq!(genere(nome), Genere::Installer, "{nome}");
        }
        for nome in ["Attrezzo Pro", "Attrezz", "Attrezzo 3.10", "Attr ezzo", "Attrezzo®", ""] {
            assert_eq!(genere(nome), Genere::Sposta, "{nome}");
        }
    }

    /// Senza nome e versione non è un installer, e nemmeno se non è un `.exe`. Nel cloud non si tocca.
    #[test]
    fn solo_exe_che_si_dichiarano() {
        let e = |s: Scaricato| Esito { scaricati: vec![s], ..Default::default() };
        assert_eq!(nuove(&e(scaricato("a.exe", 1)))[0].genere, Genere::Sposta);
        assert_eq!(nuove(&e(installer("a.msi", 1, "Attrezzo", "1")))[0].genere, Genere::Sposta);
        assert_eq!(nuove(&e(installer("a.EXE", 1, "Attrezzo", "1")))[0].genere, Genere::Installer);
        for nuvola in [Nuvola::Si, Nuvola::NonSiSa] {
            let mut s = installer("a.exe", 1, "Attrezzo", "1");
            s.file.nuvola = nuvola;
            assert_eq!(nuove(&e(s)), []);
        }
    }

    #[test]
    fn tieni_di_serie() {
        let i = intorno();
        // Mai Download o Desktop, anche se è il più corto; in qualunque sottocartella e comunque sia scritto.
        assert_eq!(tenuto(&doppione(&[r"C:\scaricati\a", r"C:\documenti\manuali\vecchi\a", r"C:\SCRIVANIA\x\a"]), &i), r"C:\documenti\manuali\vecchi\a");
        // `C:\scaricati2` non è Download.
        assert_eq!(tenuto(&doppione(&[r"C:\scaricati\a", r"C:\scaricati2\a"]), &i), r"C:\scaricati2\a");
        // A parità il più corto, poi in ordine: anche se sono tutti di passaggio.
        assert_eq!(tenuto(&doppione(&[r"C:\carte\lunga\a", r"C:\carte\b", r"C:\carte\a"]), &i), r"C:\carte\a");
        assert_eq!(tenuto(&doppione(&[r"C:\scaricati\sotto\a", r"C:\scrivania\a"]), &i), r"C:\scrivania\a");
        // Se non si sa dove sono, conta solo il più corto.
        let non_si_sa = Intorno { di_passaggio: None, ..intorno() };
        assert_eq!(tenuto(&doppione(&[r"C:\scaricati\a", r"C:\documenti\manuali\a"]), &non_si_sa), r"C:\scaricati\a");
    }

    fn con_nuvola(nuvola: Nuvola, dove: &[&str], quali: &[usize]) -> Esito {
        let mut e = doppione(dove);
        for i in quali {
            e.doppioni[0].file[*i].nuvola = nuvola;
        }
        e
    }

    #[track_caller]
    fn nel_cloud_resta(nuvola: Nuvola) {
        let dove = [r"C:\a", r"C:\carte\a", r"C:\scaricati\a", r"C:\altre\vecchie\a"];
        let p = nuove(&con_nuvola(nuvola, &dove, &[0]));
        // Si mostra ma non si sceglie, e il suo peso non si libera.
        assert_eq!((p.len(), p[0].file.len(), &p[0].nel_cloud, p[0].byte), (1, 4, &vec![0], 2 * MB));
        assert_eq!(p[0].file[p[0].nel_cloud[0]].percorso, r"C:\a");
        assert_eq!(p[0].file[p[0].tieni.unwrap()].percorso, r"C:\carte\a");
        // Una sola fuori dal cloud, o nessuna: niente da togliere.
        for quali in [&[0, 1, 2][..], &[0, 1, 2, 3]] {
            assert_eq!(nuove(&con_nuvola(nuvola, &dove, quali)), []);
        }
        let mut e = Esito { scaricati: vec![scaricato("a.pdf", 1)], ..Default::default() };
        e.scaricati[0].file.nuvola = nuvola;
        assert_eq!(nuove(&e), [], "nemmeno si sposta");
        // Le versioni si mostrano e basta.
        let mut e = Esito { versioni: vec![versioni(&[(r"C:\a v2.txt", 1), (r"C:\a.txt", 1)])], ..Default::default() };
        e.versioni[0].file[1].nuvola = nuvola;
        assert_eq!(nuove(&e)[0].nel_cloud, [1]);
    }

    #[test]
    fn cloud_resta() {
        nel_cloud_resta(Nuvola::Si);
    }

    #[test]
    fn cloud_non_si_sa_come_cloud() {
        nel_cloud_resta(Nuvola::NonSiSa);
    }

    /// Un'impronta che manca o è diversa, o una dimensione diversa: non si sa che sono uguali.
    #[test]
    fn doppioni_solo_con_tutte_le_impronte() {
        let rovine: [fn(&mut VoceFile); 3] = [|v| v.impronta = None, |v| v.impronta = Some("bb".into()), |v| v.byte += 1];
        for i in 0..3 {
            for rovina in rovine {
                let mut e = doppione(&[r"C:\a\x", r"C:\b\x", r"C:\c\x"]);
                rovina(&mut e.doppioni[0].file[i]);
                assert_eq!(nuove(&e), []);
            }
        }
        // Lo stesso file due volte non è una copia.
        assert_eq!(nuove(&doppione(&[r"C:\a\x", r"C:\a\x"])), []);
        assert_eq!(nuove(&Esito { doppioni: vec![Gruppo::default()], versioni: vec![Gruppo::default()], ..Default::default() }), []);
    }

    /// Mai un file delle ultime 24 ore, né uno con la data nel futuro.
    #[test]
    fn niente_file_recenti() {
        let con = |modificato: i64| {
            let mut e = tutto();
            e.scaricati.iter_mut().for_each(|s| s.file.modificato = modificato);
            e.doppioni[0].file[0].modificato = modificato;
            e.versioni[0].file[0].modificato = modificato;
            nuove(&e).len()
        };
        assert_eq!([con(ORA - GIORNO), con(ORA - GIORNO + 1), con(ORA), con(ORA + 9 * GIORNO), con(i64::MAX), con(i64::MIN)], [4, 0, 0, 0, 0, 4]);
    }

    #[test]
    fn gia_a_posto() {
        let mut c = config();
        c.destinazioni[0].percorso = r"C:\Scaricati".into();
        let e = Esito { scaricati: vec![scaricato("a.pdf", 1), scaricato("b.zip", 1)], ..Default::default() };
        let con = |c: &ConfigDisco, i: &Intorno| proposte(&e, c, &Risposte::default(), &[], ORA, i);
        assert_eq!(con(&c, &intorno()), []);
        // Una più interna non è ancora la sua.
        c.destinazioni[0].percorso = r"C:\scaricati\ordinati".into();
        assert_eq!(con(&c, &intorno()).len(), 2);
        // Senza destinazione, con una tolta, o una che adesso non c'è.
        let mut senza = config();
        senza.categorie[0].destinazione = None;
        senza.categorie[5].destinazione = Some("tolta".into());
        assert_eq!(con(&senza, &intorno()), []);
        assert_eq!(con(&config(), &Intorno { presenti: vec![], ..intorno() }), []);
    }

    #[test]
    fn altro_volume() {
        let e = Esito { scaricati: vec![scaricato("a.pdf", 1)], ..Default::default() };
        let mut c = config();
        for (dove, quante) in [(r"D:\archivio", 0), (r"c:\archivio", 1), (r"\\server\archivio", 0)] {
            c.destinazioni[0].percorso = dove.into();
            assert_eq!(proposte(&e, &c, &Risposte::default(), &[], ORA, &intorno()).len(), quante, "{dove}");
        }
    }

    #[test]
    fn scaricati_per_categoria() {
        let nomi = ["a.PDF", "b.docx", "c.jpg", "d.zip", "senza", ".nascosto", "e.tar.gz"];
        let e = Esito { scaricati: nomi.iter().map(|n| scaricato(n, 1)).collect(), ..Default::default() };
        let mut p = nuove(&e);
        p.sort_by_key(|p| percorsi(p)[0].to_owned());
        let gruppi: Vec<_> = p.iter().map(|p| p.file.iter().map(|f| f.percorso.rsplit('\\').next().unwrap()).collect::<Vec<_>>()).collect();
        assert_eq!(gruppi, [vec!["a.PDF", "b.docx"], vec!["c.jpg"], vec!["d.zip", "senza", ".nascosto", "e.tar.gz"]]);
        // Alla radice di un disco non si raddoppia la barra.
        let mut c = config();
        c.destinazioni[0].percorso = r"C:\".into();
        assert_eq!(proposte(&e, &c, &Risposte::default(), &[], ORA, &intorno()), [], "tutto è già lì sotto");
        // Senza una categoria per tutto il resto, il resto si lascia dov'è.
        let mut c = config();
        c.categorie.truncate(1);
        assert_eq!(proposte(&e, &c, &Risposte::default(), &[], ORA, &intorno()).len(), 1);
    }

    /// Chi è già in una proposta non è in un'altra: soprattutto la copia che resta non si toglie e non si sposta.
    #[test]
    fn un_file_in_una_sola_proposta() {
        let mut e = Esito {
            scaricati: vec![installer("attrezzo.exe", 9, "Attrezzo", "1"), scaricato("a.pdf", 4), scaricato("b.pdf", 4), scaricato("c.pdf", 4)],
            doppioni: vec![copie("aa", 9, &[r"C:\scaricati\attrezzo.exe", r"C:\carte\attrezzo.exe"]), copie("bb", 4, &[r"C:\scaricati\a.pdf", r"C:\scaricati\b.pdf"])],
            versioni: vec![versioni(&[(r"C:\scaricati\c.pdf", 4), (r"C:\scaricati\c v2.pdf", 4)])],
            ..Default::default()
        };
        let p = nuove(&e);
        // Il gemello dell'installer resta solo: non è più un doppione. `c v2` pure.
        assert_eq!(generi(&p), [Genere::Installer, Genere::Doppioni, Genere::Sposta]);
        assert_eq!(percorsi(&p[2]), [r"C:\scaricati\c.pdf"]);
        let mut visti = HashSet::new();
        assert!(p.iter().flat_map(percorsi).all(|f| visti.insert(f.to_owned())));
        // Vale anche per chi è oltre le dieci.
        e = Esito { scaricati: vec![scaricato("z.pdf", 1)], ..Default::default() };
        e.doppioni = (0..10).map(|i| copie(&format!("{i}"), 9, &[&format!(r"C:\a\{i}"), &format!(r"C:\b\{i}")])).collect();
        e.doppioni.push(copie("z", 1, &[r"C:\scaricati\z.pdf", r"C:\b\z.pdf"]));
        assert!(nuove(&e).iter().all(|p| !percorsi(p).contains(&r"C:\scaricati\z.pdf")));
    }

    #[test]
    fn al_piu_dieci() {
        let mut e = Esito::default();
        for i in 1..=15u64 {
            e.doppioni.push(copie(&format!("{i}"), i * MB, &[&format!(r"C:\a\{i}"), &format!(r"C:\b\{i}")]));
        }
        assert_eq!(nuove(&e).iter().map(|p| p.byte / MB).collect::<Vec<_>>(), [15, 14, 13, 12, 11, 10, 9, 8, 7, 6]);
    }

    /// Le versioni non hanno azioni: dopo tutte le altre, per quanto pesino, e solo nei posti che restano.
    #[test]
    fn versioni_per_ultime() {
        let mut e = Esito { versioni: vec![versioni(&[(r"C:\v\x v2", 900 * MB), (r"C:\v\x", 900 * MB)])], ..Default::default() };
        for i in 1..=9u64 {
            e.doppioni.push(copie(&format!("{i}"), i, &[&format!(r"C:\a\{i}"), &format!(r"C:\b\{i}")]));
        }
        let p = nuove(&e);
        assert_eq!((p.len(), p[9].genere), (10, Genere::Versioni));
        e.scaricati.push(scaricato("a.pdf", 1));
        assert!(nuove(&e).iter().all(|p| p.genere != Genere::Versioni));
    }

    /// Con poco spazio prima chi ne libera su quell'unità, anche se pesa meno; se no conta solo il peso.
    #[test]
    fn spazio_sotto_soglia() {
        let e = Esito {
            scaricati: vec![scaricato("grande.pdf", 90)],
            doppioni: vec![copie("c", 5, &[r"C:\a", r"C:\b\b"]), copie("d", 50, &[r"D:\a", r"D:\b\b"]), copie("cd", 7, &[r"C:\c", r"D:\c\c"])],
            ..Default::default()
        };
        let ordine = |libero: Vec<(char, u8)>| {
            let p = proposte(&e, &config(), &Risposte::default(), &[], ORA, &Intorno { libero, ..intorno() });
            p.iter().map(|p| p.byte).collect::<Vec<_>>()
        };
        for tanto in [vec![('C', 15), ('D', 60)], vec![]] {
            assert_eq!(ordine(tanto), [90, 50, 7, 5]);
        }
        // Di `cd` si toglie la copia su `D:`.
        assert_eq!(ordine(vec![('c', 14), ('D', 60)]), [5, 90, 50, 7]);
        assert_eq!(ordine(vec![('D', 3)]), [50, 7, 90, 5]);
    }

    #[test]
    fn chiave_stabile_e_senza_nomi() {
        let e = tutto();
        let chiavi = |e: &Esito| nuove(e).into_iter().map(|p| p.chiave).collect::<Vec<_>>();
        let prime = chiavi(&e);
        assert!(prime.iter().all(|c| c.len() == 64 && c.bytes().all(|b| b.is_ascii_hexdigit())));
        assert_eq!(prime.iter().collect::<HashSet<_>>().len(), 4);
        // Un altro ordine, la stessa chiave; e per i doppioni gli stessi posti, che la pagina indica col numero.
        let mut girato = e.clone();
        girato.doppioni[0].file.reverse();
        girato.versioni[0].file.reverse();
        girato.scaricati.reverse();
        assert_eq!(chiavi(&girato), prime);
        assert_eq!(nuove(&girato)[1], nuove(&e)[1]);
        // Un sì vale solo per ciò che si vedeva: un'altra copia dello stesso contenuto, un'altra destinazione, un file nel cloud.
        let mut altra = e.clone();
        altra.doppioni[0].file[1].percorso = r"C:\altrove\a.bin".into();
        assert_ne!(chiavi(&altra)[1], prime[1]);
        let mut c = config();
        c.categorie[0].sotto = "Altre".into();
        let p = proposte(&e, &c, &Risposte::default(), &[programma("Attrezzo", "4")], ORA, &intorno());
        assert_eq!((&p[1].chiave, p[2].chiave == prime[2]), (&prime[1], false));
        let mut tre = e.clone();
        let terza = VoceFile { percorso: r"C:\carte\b.bin".into(), ..tre.doppioni[0].file[0].clone() };
        tre.doppioni[0].file.push(terza);
        let prima = chiavi(&tre);
        tre.doppioni[0].file[2].nuvola = Nuvola::Si;
        assert!(!prima.contains(&chiavi(&tre)[1]));
        // Due copie della stessa cartella: stesse dimensioni e date, proposte diverse.
        let due = Esito { versioni: ["a", "b"].map(|d| versioni(&[(&format!(r"C:\{d}\x v2"), 1), (&format!(r"C:\{d}\x"), 1)])).into(), ..Default::default() };
        let c = chiavi(&due);
        assert!(c.len() == 2 && c[0] != c[1]);
    }

    /// Quante volte più del dovuto costano `volte` cose per una: circa 1 se il costo è in proporzione, `volte` se cresce col quadrato.
    /// `f` misura il lavoro su tante cose quante gliene si dicono. Le poche si misurano `volte` volte di seguito: le due misure durano
    /// uguale, una accanto all'altra, e un PC carico le rallenta tutte e due. Vale il giro migliore, e ci si ferma al primo sotto `limite`.
    pub(crate) fn di_troppo(poche: usize, volte: usize, limite: f64, f: impl Fn(usize) -> std::time::Duration) -> f64 {
        let mut migliore = f64::MAX;
        for _ in 0..5 {
            let piccole: std::time::Duration = (0..volte).map(|_| f(poche)).sum();
            migliore = migliore.min(f(poche * volte).as_secs_f64() / piccole.as_secs_f64());
            if migliore < limite {
                break;
            }
        }
        migliore
    }

    /// Trentamila voci costano come trenta volte mille: se ognuna si confrontasse con tutte, molto di più.
    #[test]
    fn tante_voci() {
        let troppo = di_troppo(1_000, 30, 1.7, |n| {
            let mut e = Esito::default();
            for i in 0..n {
                e.scaricati.push(installer(&format!("{i}.exe"), 1, &format!("P{i}"), "1"));
                e.doppioni.push(copie(&format!("{i}"), 1, &[&format!(r"C:\a\{i}"), &format!(r"C:\b\{i}")]));
            }
            e.versioni.push(Gruppo { file: (0..n).map(|i| voce(&format!(r"C:\v\{i}"), 1)).collect(), byte_recuperabili: 0 });
            let installati: Vec<_> = (0..n).map(|i| programma(&format!("P{i}"), "1")).collect();
            let mut r = Risposte::default();
            let da = std::time::Instant::now();
            let p = proposte(&e, &config(), &r, &installati, ORA, &intorno());
            assert_eq!((p.len(), p[0].file.len()), (10, n));
            r.rispondi(&p[0], Risposta::No, ORA);
            proposte(&e, &config(), &r, &installati, ORA, &intorno());
            da.elapsed()
        });
        println!("tante_voci: {troppo:.2}");
        assert!(troppo < 1.7, "trenta volte le voci, {troppo:.2} volte il tempo dovuto");
    }

    #[test]
    fn risposte_salvate_e_rilette() {
        let b = Banco::nuovo();
        let mut r = Risposte::leggi(&b.dati(), ORA);
        assert!(r.date.is_empty() && nomi(&b.dati()).is_empty(), "leggere non scrive");
        let p = nuove(&tutto());
        r.rispondi(&p[0], Risposta::No, ORA);
        r.rispondi(&p[1], Risposta::piu_tardi(ORA), ORA);
        r.salva(&b.dati()).unwrap();
        assert_eq!(nomi(&b.dati()), [FILE]);
        assert!(Risposte::leggi(&b.dati(), ORA) == r);
        let testo = fs::read_to_string(b.dati().join(FILE)).unwrap();
        assert!(!testo.contains("attrezzo") && !testo.contains("carte") && !testo.contains("aa\""), "{testo}");
        // «Più tardi» scade dopo sette giorni, «No» dopo dodici mesi, se intanto si è risposto ad altro. Anche sul disco.
        let rilette = |ora: i64| {
            let mut r = Risposte::leggi(&b.dati(), ora);
            r.salva(&b.dati()).unwrap();
            assert!(Risposte::leggi(&b.dati(), ORA).date == r.date);
            r
        };
        assert_eq!([rilette(ORA + PIU_TARDI - 1).date.len(), rilette(ORA + PIU_TARDI).date.len()], [2, 1]);
        r = rilette(ORA + PIU_TARDI);
        r.rispondi(&p[2], Risposta::No, ORA + TENUTA - 30 * GIORNO);
        r.salva(&b.dati()).unwrap();
        assert_eq!(rilette(ORA + TENUTA - 1).date.len(), 2);
        let ultime = rilette(ORA + TENUTA);
        assert_eq!((ultime.date.len(), ultime.a(Genere::Sposta, &p[2].file[0], ORA + TENUTA)), (1, Some(Risposta::No)));
    }

    /// Con un orologio sbagliato le risposte scadute non valgono, ma non si buttano: tornato giusto, ci sono ancora.
    #[test]
    fn orologio_sbagliato_non_butta_le_risposte() {
        let b = Banco::nuovo();
        let p = nuove(&tutto());
        let mut r = Risposte::default();
        r.rispondi(&p[0], Risposta::No, ORA);
        r.rispondi(&p[1], Risposta::piu_tardi(ORA), ORA);
        r.salva(&b.dati()).unwrap();
        let quante = |ora: i64| Risposte::leggi(&b.dati(), ora).date.len();
        // Più di sessanta giorni dopo l'ultima risposta, o prima di lei, può essere l'orologio.
        assert_eq!([quante(ORA + SALTO), quante(ORA + SALTO + 1), quante(ORA - 1), quante(ORA - 30 * GIORNO)], [1, 2, 2, 2]);
        // Avanti di anni, si risponde e si salva più volte.
        let poi = ORA + 10 * TENUTA;
        let mut r = Risposte::leggi(&b.dati(), poi);
        assert_eq!(r.a(Genere::Installer, &p[0].file[0], poi), None);
        for altra in &p[2..] {
            r.rispondi(altra, Risposta::No, poi);
            r.salva(&b.dati()).unwrap();
        }
        let r = Risposte::leggi(&b.dati(), ORA + 60);
        assert_eq!(r.a(Genere::Installer, &p[0].file[0], ORA + 60), Some(Risposta::No));
        assert_eq!(r.a(Genere::Doppioni, &p[1].file[0], ORA + 60), Some(Risposta::piu_tardi(ORA)));
    }

    #[test]
    fn risposte_rovinate_non_fermano() {
        let b = Banco::nuovo();
        let p = nuove(&tutto());
        for (n, rovina) in ["", "{", r#"{"versione":2,"risposte":{}}"#, r#"{"versione":1}"#].into_iter().enumerate() {
            fs::write(b.dati().join(FILE), rovina).unwrap();
            let mut r = Risposte::leggi(&b.dati(), ORA);
            assert!(r.date.is_empty());
            assert_eq!(fs::read_to_string(b.dati().join(FILE)).unwrap(), rovina);
            r.rispondi(&p[0], Risposta::No, ORA);
            r.salva(&b.dati()).unwrap();
            assert_eq!(fs::read_to_string(b.dati().join(format!("{ROTTO}-{}", n + 1))).unwrap(), rovina);
            assert!(Risposte::leggi(&b.dati(), ORA) == r);
        }
        // Se la copia non riesce non si copre niente.
        fs::write(b.dati().join(FILE), "[").unwrap();
        fs::create_dir(b.dati().join(format!("{ROTTO}-5.tmp"))).unwrap();
        assert!(Risposte::default().salva(&b.dati()).is_err());
        assert_eq!(fs::read_to_string(b.dati().join(FILE)).unwrap(), "[");
    }

    /// Bloccato mentre si leggeva: salvando, ciò che c'era non si perde, e di uno stesso file vale la risposta nuova.
    #[test]
    fn risposte_non_lette_non_si_perdono() {
        let b = Banco::nuovo();
        let p = nuove(&tutto());
        let mut prima = Risposte::default();
        prima.rispondi(&p[0], Risposta::No, ORA);
        prima.rispondi(&p[1], Risposta::No, ORA);
        prima.salva(&b.dati()).unwrap();
        let mut r = Risposte::default();
        r.rispondi(&p[1], Risposta::piu_tardi(ORA), ORA);
        r.salva(&b.dati()).unwrap();
        assert_eq!(r.a(Genere::Installer, &p[0].file[0], ORA), Some(Risposta::No));
        assert_eq!(r.a(Genere::Doppioni, &p[1].file[0], ORA), Some(Risposta::piu_tardi(ORA)));
    }

    #[test]
    fn nome_con_direzione() {
        for (percorso, atteso) in [
            ("C:\\x\\fattura\u{202E}fdp.exe", "fatturafdp.exe"),
            ("C:\\x\\a\nb\r\n\tc\u{7}.txt", "a b c .txt"),
            ("C:\\x\\a\u{200B}b\u{2066}c\u{FEFF}\u{206A}\u{FFF9}.txt", "abc.txt"),
            ("C:\\x\\foto.pdf                                   .exe", "foto.pdf .exe"),
            ("C:\\x\\a\u{2028}b.txt", "a b.txt"),
            (r"C:\x\relazione è 日本.pdf", "relazione è 日本.pdf"),
            ("C:\\x\\foto.pdf\u{2800}\u{2800}\u{2800}\u{3164}\u{a0}\u{2003}\u{200A}\u{FFA0}\u{3000}.exe", "foto.pdf .exe"),
            ("C:\\x\\a\u{115F}\u{1160}\u{1D159}b.txt", "a b.txt"),
            ("C:\\x\\\u{2800}\u{3164}", "(nome illeggibile)"),
            ("Attrezzo", "Attrezzo"),
            ("C:\\x\\\u{202E}\u{200B}", "(nome illeggibile)"),
            ("", "(nome illeggibile)"),
        ] {
            assert_eq!(nome_a_schermo(percorso), atteso, "{percorso:?}");
        }
        // Per agire resta il percorso vero.
        let strano = "C:\\scaricati\\fattura\u{202E}fdp.exe";
        let mut e = Esito { scaricati: vec![scaricato("x", 1)], ..Default::default() };
        e.scaricati[0].file.percorso = strano.into();
        assert_eq!(percorsi(&nuove(&e)[0]), [strano]);
    }

    #[test]
    fn nome_lungo_accorciato_in_mezzo() {
        let di = |n: usize, est: &str| format!("C:\\x\\{}{est}", "è".repeat(n));
        assert_eq!(nome_a_schermo(&di(76, ".pdf")).chars().count(), 80);
        assert!(!nome_a_schermo(&di(76, ".pdf")).contains('…'));
        let corto = nome_a_schermo(&di(77, ".pdf"));
        assert!(corto.chars().count() == 80 && corto.contains('…') && corto.ends_with(".pdf") && corto.starts_with('è'), "{corto}");
        // Un nome che finge un'altra estensione lontano dalla fine.
        let finto = nome_a_schermo(&format!("C:\\x\\{}.pdf{}.exe", "a".repeat(30), "\u{a0}b".repeat(60)));
        assert!(finto.chars().count() == 80 && finto.ends_with(".exe"), "{finto}");
        let est = format!(".{}", "x".repeat(50));
        assert!(nome_a_schermo(&di(100, &est)).ends_with(&format!("è{est}")) || nome_a_schermo(&di(100, &est)).ends_with(&format!("…{est}")));
        assert_eq!(nome_a_schermo(&di(1, &format!(".{}", "x".repeat(300)))).chars().count(), 80);
    }

    #[test]
    fn quantita_in_italiano() {
        let gb = 1024 * MB;
        for (byte, atteso) in [
            (0, "0 byte"),
            (1023, "1023 byte"),
            (1024, "1 KB"),
            (1536, "1,5 KB"),
            (96 * MB, "96 MB"),
            (MB - 1, "1 MB"),
            (gb + gb * 8 / 10, "1,8 GB"),
            (gb * 996 / 100, "10 GB"),
            (gb * 92 + 1, "92 GB"),
            (gb * 1023 + gb * 9 / 10, "1 TB"),
            (u64::MAX, "16 EB"),
        ] {
            assert_eq!(quanto(byte), atteso, "{byte}");
        }
    }

    #[test]
    fn debug_senza_percorsi() {
        let segreto = || "segreto".to_owned();
        let mut p = nuove(&tutto()).remove(2);
        p.chiave = segreto();
        p.file[0].percorso = segreto();
        p.dove = Some(Arrivo { destinazione: segreto(), cartella: segreto() });
        let mut r = Risposte::default();
        r.date.insert(segreto(), Data { quando: ORA, risposta: Risposta::No });
        let i = Intorno { libero: vec![('C', 1)], di_passaggio: Some([segreto(), segreto()]), presenti: vec![segreto()] };
        let testo = format!("{p:?} {:?} {r:?} {:?} {i:?}", p.dove, programma("segreto", "segreto"));
        assert!(!testo.contains("segreto"), "{testo}");
    }
}
