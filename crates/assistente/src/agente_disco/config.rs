//! La configurazione dell'agente disco (`disco.json`), e la prova di una destinazione prima di salvarla.
//!
//! Dalla configurazione dipendono le protezioni: perciò qui, al contrario di `assistente.json`, **ciò che non si capisce non
//! vale mai come di serie**. Un file che manca, rovinato, incompleto o di una versione più nuova ferma il modulo e resta
//! com'è. Solo i numeri fuori misura si riportano nei limiti.
//!
//! Accanto c'è `disco-confermata.json`, l'ultima configurazione scritta da isola (D10): se qualcuno riduce una protezione da
//! fuori, le due non tornano e il modulo si ferma finché la persona non conferma o torna indietro. Si scrive sempre prima
//! `disco.json`: un arresto in mezzo lascia la confermata vecchia, e al più si chiede una conferma di troppo.
//!
//! Leggere non scrive mai niente.

use std::fmt;
use std::fs::{self, File};
use std::io;
use std::os::windows::fs::OpenOptionsExt;
use std::path::Path;
use std::time::{Duration, Instant};

use casa_core::config::{leggi_riprovando, scrivi_atomico, Extra};
use disco::perimetro::{adatto, componenti, risolto, Componenti};
use disco_azioni::luogo::{arrivo, Luoghi};
use disco_protocollo::azioni::Motivo;
use serde::{Deserialize, Deserializer, Serialize};
use windows::Win32::Foundation::GENERIC_WRITE;
use windows::Win32::Storage::FileSystem as win;

use super::{richiesta, CartellaNota, Sistema, SistemaVero};

const FILE: &str = "disco.json";
const CONFERMATA: &str = "disco-confermata.json";
/// La versione del formato che si scrive e si legge.
const VERSIONE: u32 = 1;

const COPIE: (u8, u8) = (1, 3);
const DOPPIONI_KB: (u32, u32) = (1, 1024 * 1024);
/// Oltre la metà del disco l'avviso di spazio sarebbe sempre acceso.
const SPAZIO_PERCENTO: (u8, u8) = (1, 50);
const GIORNI: (u8, u8) = (1, 90);
const MINUTI: (u16, u16) = (1, 240);

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConfigDisco {
    pub versione: u32,
    /// Cartelle da guardare.
    pub guarda: Vec<String>,
    pub escluse: Vec<String>,
    /// Cartelle nel cloud segnate a mano.
    pub cloud: Vec<String>,
    pub destinazioni: Vec<Destinazione>,
    pub categorie: Vec<Categoria>,
    /// Copie verificate prima di togliere un originale: 1, 2 o 3. In I2 non le usa ancora nessuno.
    #[serde(deserialize_with = "copie")]
    pub copie: u8,
    pub soglie: Soglie,
    pub quando: Quando,
    #[serde(flatten)]
    pub extra: Extra,
}

/// Una cartella dove si possono mettere i file.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Destinazione {
    /// A caso, mai riusato: una categoria che indica una destinazione tolta non ne trova un'altra al suo posto.
    pub id: String,
    pub nome: String,
    /// Per dove porta davvero.
    pub percorso: String,
    /// GUID e numero di serie del volume: vedi [`presente`].
    pub volume: String,
    #[serde(flatten)]
    pub extra: Extra,
}

/// Un tipo di file, e dove va.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Categoria {
    pub id: String,
    pub nome: String,
    /// Minuscole e senza punto. Vuoto = tutto ciò che non sta nelle altre.
    pub estensioni: Vec<String>,
    /// L'`id` di una destinazione. `None`, o una che non c'è più: non si propone di spostare.
    pub destinazione: Option<String>,
    /// La sottocartella nella destinazione, `Fatture\2026`. Vuota = la destinazione stessa.
    pub sotto: String,
    #[serde(flatten)]
    pub extra: Extra,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Soglie {
    /// Sotto questa misura non si cercano doppioni.
    #[serde(deserialize_with = "doppioni_kb")]
    pub doppioni_kb: u32,
    /// Sotto questa parte di spazio libero si avvisa.
    #[serde(deserialize_with = "spazio_percento")]
    pub spazio_percento: u8,
    #[serde(flatten)]
    pub extra: Extra,
}

/// Quando partono i giri (spec §5, D11).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Quando {
    #[serde(deserialize_with = "giorni")]
    pub leggero_giorni: u8,
    #[serde(deserialize_with = "giorni")]
    pub profondo_giorni: u8,
    /// Minuti senza tastiera né mouse.
    #[serde(deserialize_with = "minuti")]
    pub inattivo_minuti: u16,
    pub solo_a_corrente: bool,
    #[serde(flatten)]
    pub extra: Extra,
}

/// Un numero riportato nei limiti; ciò che non è un numero resta un errore.
fn nei_limiti<'de, D: Deserializer<'de>, T: Into<f64>>(d: D, (minimo, massimo): (T, T)) -> Result<f64, D::Error> {
    Ok(f64::deserialize(d)?.clamp(minimo.into(), massimo.into()))
}

fn copie<'de, D: Deserializer<'de>>(d: D) -> Result<u8, D::Error> {
    nei_limiti(d, COPIE).map(|n| n as u8)
}

fn doppioni_kb<'de, D: Deserializer<'de>>(d: D) -> Result<u32, D::Error> {
    nei_limiti(d, DOPPIONI_KB).map(|n| n as u32)
}

fn spazio_percento<'de, D: Deserializer<'de>>(d: D) -> Result<u8, D::Error> {
    nei_limiti(d, SPAZIO_PERCENTO).map(|n| n as u8)
}

fn giorni<'de, D: Deserializer<'de>>(d: D) -> Result<u8, D::Error> {
    nei_limiti(d, GIORNI).map(|n| n as u8)
}

fn minuti<'de, D: Deserializer<'de>>(d: D) -> Result<u16, D::Error> {
    nei_limiti(d, MINUTI).map(|n| n as u16)
}

impl fmt::Debug for ConfigDisco {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ConfigDisco")
            .field("versione", &self.versione)
            .field("guarda", &self.guarda.len())
            .field("escluse", &self.escluse.len())
            .field("cloud", &self.cloud.len())
            .field("destinazioni", &self.destinazioni.len())
            .field("categorie", &self.categorie.len())
            .field("copie", &self.copie)
            .finish_non_exhaustive()
    }
}

impl fmt::Debug for Destinazione {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Destinazione").finish_non_exhaustive()
    }
}

impl fmt::Debug for Categoria {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Categoria").field("estensioni", &self.estensioni.len()).field("destinazione", &self.destinazione.is_some()).finish_non_exhaustive()
    }
}

impl ConfigDisco {
    /// Quella da cui parte la guida della prima accensione: le cartelle di Windows che stanno su questo PC, nessuna esclusa
    /// e nessuna destinazione.
    pub fn di_serie(s: &dyn Sistema) -> Self {
        let mut guarda: Vec<String> = Vec::new();
        for quale in [CartellaNota::Download, CartellaNota::Desktop, CartellaNota::Documenti, CartellaNota::Immagini, CartellaNota::Video] {
            let vera = s.nota(quale).and_then(|p| vera(s.luoghi(), &p));
            // Due possono portare nello stesso posto.
            guarda.extend(vera.and_then(|(p, _)| p.to_str().map(str::to_owned)).filter(|p| !guarda.contains(p)));
        }
        let categoria = |(id, nome, estensioni): (&str, &str, &str)| Categoria {
            id: id.into(),
            nome: nome.into(),
            estensioni: estensioni.split_whitespace().map(str::to_owned).collect(),
            destinazione: None,
            sotto: String::new(),
            extra: Extra::new(),
        };
        Self {
            versione: VERSIONE,
            guarda,
            escluse: Vec::new(),
            cloud: Vec::new(),
            destinazioni: Vec::new(),
            categorie: CATEGORIE.map(categoria).into(),
            copie: 2,
            soglie: Soglie { doppioni_kb: 100, spazio_percento: 15, extra: Extra::new() },
            quando: Quando { leggero_giorni: 1, profondo_giorni: 7, inattivo_minuti: 10, solo_a_corrente: true, extra: Extra::new() },
            extra: Extra::new(),
        }
    }

    /// Se si può usare senza dubbi: ogni `id` indica una cosa sola, e nessuna sottocartella esce dalla sua destinazione.
    fn coerente(&self) -> bool {
        let unici = |id: Vec<&String>| id.iter().enumerate().all(|(i, uno)| !uno.is_empty() && !id[..i].contains(uno));
        // Le regole dei nomi sono quelle di un percorso intero; `join` butterebbe via la destinazione, se `sotto` ne fosse uno.
        let dentro = |sotto: &str| sotto.is_empty() || componenti(Path::new(&format!(r"C:\{sotto}"))).is_some();
        self.versione == VERSIONE
            && unici(self.destinazioni.iter().map(|d| &d.id).collect())
            && unici(self.categorie.iter().map(|c| &c.id).collect())
            && self.categorie.iter().all(|c| !c.sotto.starts_with('\\') && dentro(&c.sotto))
    }
}

/// Le categorie di partenza (spec §5 bis): `id`, nome, estensioni.
const CATEGORIE: [(&str, &str, &str); 6] = [
    ("documenti", "Documenti", "pdf doc docx odt rtf txt md xls xlsx ods csv ppt pptx odp epub"),
    ("foto", "Foto", "jpg jpeg png gif webp heic heif bmp tif tiff raw dng cr2 cr3 nef arw"),
    ("video", "Video", "mp4 mov mkv avi webm m4v wmv mpg mpeg"),
    ("musica", "Musica", "mp3 flac wav m4a aac ogg opus wma aiff"),
    ("programmi", "Programmi", "exe msi msix msixbundle appx appxbundle"),
    ("altro", "Altro", ""),
];

/// Che cosa c'è sul disco.
#[allow(clippy::large_enum_variant)] // una per volta, letta e subito aperta
#[derive(Debug, Clone, PartialEq)]
pub enum Lettura {
    /// Mai acceso: si parte dalla guida.
    MaiConfigurato,
    Pronta(ConfigDisco),
    /// Nessun giro e nessuna azione finché la persona non sceglie.
    Ferma(MotivoFermo),
}

#[derive(Debug, Clone, PartialEq)]
pub enum MotivoFermo {
    /// `disco.json` c'era e non c'è più.
    Manca,
    Illeggibile,
    /// L'ha scritto una versione di isola più nuova.
    VersioneNuova,
    /// Qualcuno ha ridotto le protezioni da fuori.
    Ridotta(Vec<Riduzione>),
    /// La copia confermata manca o non si legge: non si può sapere se qualcuno ha ridotto le protezioni.
    NonConfermata,
}

/// Una protezione in meno rispetto all'ultima configurazione scritta da isola, coi percorsi com'erano scritti.
#[derive(Clone, PartialEq, Eq)]
pub enum Riduzione {
    EsclusaTolta(String),
    CloudTolto(String),
    GuardataAggiunta(String),
    DestinazioneNuova { nome: String, percorso: String },
    DestinazioneCambiata { nome: String, percorso: String },
    MenoCopie { erano: u8, sono: u8 },
}

impl fmt::Debug for Riduzione {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::EsclusaTolta(_) => "EsclusaTolta",
            Self::CloudTolto(_) => "CloudTolto",
            Self::GuardataAggiunta(_) => "GuardataAggiunta",
            Self::DestinazioneNuova { .. } => "DestinazioneNuova",
            Self::DestinazioneCambiata { .. } => "DestinazioneCambiata",
            Self::MenoCopie { .. } => "MenoCopie",
        })
    }
}

/// Legge la configurazione da `dati`, la cartella di [`cartella_dati`](super::cartella_dati). `configurato` è
/// `disco_configurato` di `assistente.json`; se dice di no ma i file ci sono, valgono i file.
pub fn leggi(dati: &Path, configurato: bool) -> Lettura {
    leggi_con(dati, configurato, &SistemaVero::default())
}

fn leggi_con(dati: &Path, configurato: bool, s: &dyn Sistema) -> Lettura {
    let c = match carica(&dati.join(FILE)) {
        Ok(c) => c,
        Err(MotivoFermo::Manca) if !configurato && matches!(dati.join(CONFERMATA).try_exists(), Ok(false)) => return Lettura::MaiConfigurato,
        Err(m) => return Lettura::Ferma(m),
    };
    match confronta(dati, &c, s) {
        Some(m) => Lettura::Ferma(m),
        None => Lettura::Pronta(c),
    }
}

/// Un file di configurazione: solo intero e coerente, se no perché no.
fn carica(file: &Path) -> Result<ConfigDisco, MotivoFermo> {
    #[derive(Deserialize)]
    struct SoloVersione {
        versione: u32,
    }
    let byte = leggi_riprovando(|| fs::read(file)).map_err(|_| MotivoFermo::Illeggibile)?.ok_or(MotivoFermo::Manca)?;
    // Il segno che qualche editor mette in testa.
    let byte = byte.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&byte);
    let SoloVersione { versione } = serde_json::from_slice(byte).map_err(|_| MotivoFermo::Illeggibile)?;
    if versione > VERSIONE {
        return Err(MotivoFermo::VersioneNuova);
    }
    // Dai byte, non da un `Value`: di una chiave scritta due volte terrebbe l'ultima, e la prima sparirebbe in silenzio.
    serde_json::from_slice(byte).ok().filter(ConfigDisco::coerente).ok_or(MotivoFermo::Illeggibile)
}

/// Perché `c`, letta dal disco, non vale ancora.
fn confronta(dati: &Path, c: &ConfigDisco, s: &dyn Sistema) -> Option<MotivoFermo> {
    let Ok(prima) = carica(&dati.join(CONFERMATA)) else { return Some(MotivoFermo::NonConfermata) };
    let r = riduzioni(&prima, c, s.luoghi());
    (!r.is_empty()).then_some(MotivoFermo::Ridotta(r))
}

/// Un percorso com'è scritto e, se la cartella c'è, per dove porta.
struct Forma<'a> {
    testo: &'a str,
    scritta: Option<Componenti>,
    vera: Option<Componenti>,
}

impl<'a> Forma<'a> {
    fn di(l: &Luoghi, testo: &'a str) -> Self {
        let p = Path::new(testo);
        Self { testo, scritta: componenti(p), vera: vera(l, p).map(|(_, c)| c) }
    }

    /// Se sono la stessa cartella. Una dentro l'altra non basta: nel dubbio si chiede.
    fn stessa(&self, altra: &Self) -> bool {
        let uguali = |a: &Option<Componenti>, b: &Option<Componenti>| a.is_some() && a == b;
        self.testo == altra.testo || uguali(&self.scritta, &altra.scritta) || uguali(&self.vera, &altra.vera)
    }
}

/// Dove porta una cartella di questo PC. Le altre non si cercano: sveglierebbero chi sta in rete.
fn vera(l: &Luoghi, p: &Path) -> Option<(std::path::PathBuf, Componenti)> {
    componenti(p)?;
    if !(l.fissa)(p.ancestors().last()?) {
        return None;
    }
    risolto((l.risolvi)(p).ok()?)
}

/// Le protezioni che c'erano in `prima` e in `ora` non ci sono più.
fn riduzioni(prima: &ConfigDisco, ora: &ConfigDisco, l: &Luoghi) -> Vec<Riduzione> {
    fn forme<'a>(l: &Luoghi, elenco: &'a [String]) -> Vec<Forma<'a>> {
        elenco.iter().map(|p| Forma::di(l, p)).collect()
    }
    // Quelle di `di` che in `rispetto_a` non ci sono.
    let in_piu = |di: &[String], rispetto_a: &[String], quale: fn(String) -> Riduzione| -> Vec<Riduzione> {
        let altre = forme(l, rispetto_a);
        forme(l, di).iter().filter(|f| !altre.iter().any(|a| a.stessa(f))).map(|f| quale(f.testo.to_owned())).collect()
    };
    let mut r = in_piu(&prima.escluse, &ora.escluse, Riduzione::EsclusaTolta);
    r.extend(in_piu(&prima.cloud, &ora.cloud, Riduzione::CloudTolto));
    r.extend(in_piu(&ora.guarda, &prima.guarda, Riduzione::GuardataAggiunta));
    for d in &ora.destinazioni {
        let (nome, percorso) = (d.nome.clone(), d.percorso.clone());
        match prima.destinazioni.iter().find(|p| p.id == d.id) {
            None => r.push(Riduzione::DestinazioneNuova { nome, percorso }),
            // Anche il nome: è ciò che la persona legge quando dice di sì.
            Some(p) if p.nome != d.nome || p.volume != d.volume || !Forma::di(l, &p.percorso).stessa(&Forma::di(l, &d.percorso)) => {
                r.push(Riduzione::DestinazioneCambiata { nome, percorso });
            }
            Some(_) => {}
        }
    }
    if ora.copie < prima.copie {
        r.push(Riduzione::MenoCopie { erano: prima.copie, sono: ora.copie });
    }
    r
}

/// Salva ciò che la persona ha scelto in isola, e lo dà per confermato. Se sul disco c'è una configurazione rovinata o più
/// nuova rifiuta e non la tocca. Con un errore può essere rimasta sul disco quella nuova, ma mai come confermata.
/// Solo un thread per volta, e su una configurazione appena riletta: chi salva quella che aveva in memoria toglierebbe
/// un'esclusa aggiunta da fuori intanto.
pub fn salva(dati: &Path, c: &ConfigDisco) -> io::Result<()> {
    match carica(&dati.join(FILE)) {
        Ok(_) | Err(MotivoFermo::Manca) => sostituisci(dati, c),
        Err(_) => Err(io::ErrorKind::InvalidData.into()),
    }
}

/// Come [`salva`], anche al posto di una configurazione rovinata o più nuova: solo dopo che la persona ha scelto di
/// ricominciare.
pub fn sostituisci(dati: &Path, c: &ConfigDisco) -> io::Result<()> {
    if !c.coerente() {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let json = serde_json::to_vec_pretty(c).map_err(|_| io::ErrorKind::InvalidInput)?;
    scrivi_atomico(&dati.join(FILE), &json)?;
    scrivi_atomico(&dati.join(CONFERMATA), &json)
}

/// La persona conferma ciò che ha visto in `motivo` ([`MotivoFermo::Ridotta`] o [`MotivoFermo::NonConfermata`]). Se intanto
/// il file è cambiato ancora non si conferma niente: va riletto e mostrato di nuovo.
pub fn conferma(dati: &Path, motivo: &MotivoFermo, s: &dyn Sistema) -> io::Result<ConfigDisco> {
    let c = carica(&dati.join(FILE)).map_err(|_| io::ErrorKind::InvalidData)?;
    if confronta(dati, &c, s).as_ref() != Some(motivo) {
        return Err(io::ErrorKind::InvalidData.into());
    }
    sostituisci(dati, &c)?;
    Ok(c)
}

/// La persona rivuole l'ultima configurazione confermata, qualunque cosa ci sia adesso in `disco.json`.
pub fn torna_indietro(dati: &Path) -> io::Result<ConfigDisco> {
    let c = carica(&dati.join(CONFERMATA)).map_err(|_| io::ErrorKind::InvalidData)?;
    sostituisci(dati, &c)?;
    Ok(c)
}

/// Le cartelle delicate da proporre come escluse quando si aggiunge `cartella`: quelle che ci sono, se dentro c'è tutta la
/// cartella dell'utente (O12).
pub fn escluse_consigliate(cartella: &str, s: &dyn Sistema) -> Vec<String> {
    let l = s.luoghi();
    let (Some((utente, sua)), Some((_, scelta))) = (s.nota(CartellaNota::Utente).and_then(|p| vera(l, &p)), vera(l, Path::new(cartella))) else {
        return Vec::new();
    };
    if !sua.starts_with(&scelta) {
        return Vec::new();
    }
    // Solo cartelle: un file fra le escluse farebbe rifiutare tutta la richiesta.
    let c_e = |nome: &str| Some(utente.join(nome)).filter(|p| vera(l, p).is_some()).and_then(|p| p.to_str().map(str::to_owned));
    [".ssh", ".gnupg", ".aws", ".azure", ".kube"].into_iter().filter_map(c_e).collect()
}

/// Se la destinazione è ancora quella: la stessa cartella, sullo stesso volume. Con un altro disco dietro la stessa
/// lettera è mancante, e non ci si mette niente.
pub fn presente(d: &Destinazione, s: &dyn Sistema) -> bool {
    let p = Path::new(&d.percorso);
    vera(s.luoghi(), p).is_some_and(|(_, c)| Some(c) == componenti(p)) && s.volume(p).as_ref() == Some(&d.volume)
}

const SOLO_QUESTO_PC: &str = "Per ora solo cartelle su questo PC.";

/// Prova una cartella scelta come destinazione, e la dà pronta da salvare; se no la frase per la persona. Le regole sono
/// quelle con cui si spostano i file (`disco_azioni::luogo`); prima si guarda ciò che ha una frase sua.
pub fn valida_destinazione(p: &str, c: &ConfigDisco, s: &dyn Sistema) -> Result<Destinazione, String> {
    let l = s.luoghi();
    let scelta = Path::new(p);
    let in_rete = || format!("{SOLO_QUESTO_PC} Questa è in rete.");
    let altro_disco = || format!("{SOLO_QUESTO_PC} Questa è su un disco rimovibile o di un altro tipo.");
    if p.starts_with(r"\\") {
        return Err(in_rete());
    }
    componenti(scelta).ok_or("Questa cartella non si può usare.")?;
    let unita = scelta.ancestors().last().unwrap_or(scelta);
    if s.di_rete(unita) {
        return Err(in_rete());
    }
    if !(l.fissa)(unita) {
        return Err(altro_disco());
    }
    let (percorso, vera_sua) = vera(l, scelta).ok_or("Questa cartella non c'è, o non si può aprire.")?;
    if !(l.fissa)(&percorso) || !adatto(&percorso, &l.file_system) {
        return Err(altro_disco());
    }
    let testo = percorso.to_str().ok_or("Questa cartella non si può usare.")?.to_owned();

    // Prima senza le scelte della persona: ciò che si rifiuta qui lo rifiuta Windows, o il cloud.
    let guarda_dove = |escluse: &[String], cloud: &[String]| {
        let r = disco_protocollo::Richiesta { escluse: escluse.to_vec(), cloud: cloud.to_vec(), ..richiesta(Vec::new()) };
        arrivo(l, &r, &percorso).and_then(|a| if a.mancano.is_empty() { Ok(()) } else { Err(Motivo::Sparito) })
    };
    let nel_cloud = "Questa cartella è sincronizzata nel cloud, o non si riesce a saperlo: per ora isola non ci mette file.";
    guarda_dove(&[], &[]).map_err(|m| match m {
        Motivo::NelCloud => nel_cloud,
        Motivo::FuoriPerimetro => "Qui isola non mette file: è una cartella di Windows o dei programmi, o sta in un progetto Git.",
        _ => "Questa cartella non c'è, o non si può aprire.",
    })?;
    // Una che manca farebbe rifiutare tutto, e la colpa non sarebbe della destinazione.
    if let Some(manca) = c.escluse.iter().chain(&c.cloud).find(|e| vera(l, Path::new(e)).is_none()) {
        return Err(format!("Prima va sistemata «{manca}», fra le escluse o nel cloud: non si trova."));
    }
    guarda_dove(&c.escluse, &c.cloud).map_err(|m| if m == Motivo::NelCloud { nel_cloud } else { "Questa cartella è dentro una che hai escluso." })?;
    // Ciò che è già a posto non deve tornare fra le cose da riordinare.
    for g in &c.guarda {
        let f = Forma::di(l, g);
        if f.vera.or(f.scritta).is_some_and(|sua| sua.starts_with(&vera_sua)) {
            return Err(format!("Questa cartella contiene «{g}», che è fra quelle da guardare: scegline una più interna."));
        }
    }
    let volume = s.volume(&percorso).ok_or("Non si riesce a riconoscere il disco di questa cartella.")?;
    prova_di_scrittura(&percorso, &*l.esiste)?;
    let nome = percorso.file_name().and_then(|n| n.to_str()).unwrap_or(&testo).to_owned();
    Ok(Destinazione { id: a_caso().ok_or("Qualcosa non ha funzionato: riprova.")?, nome, percorso: testo, volume, extra: Extra::new() })
}

/// Sedici cifre a caso.
fn a_caso() -> Option<String> {
    use ring::rand::{SecureRandom, SystemRandom};
    let mut byte = [0; 8];
    SystemRandom::new().fill(&mut byte).ok()?;
    Some(format!("{:016x}", u64::from_ne_bytes(byte)))
}

/// Crea nella cartella un file nuovo, ci scrive e lo toglie. Lo toglie Windows quando si chiude, comunque vada e anche se
/// isola si ferma lì: non si elimina mai per nome, perché con quel nome potrebbe esserci un file di altri.
///
/// `FILE_FLAG_DELETE_ON_CLOSE` (https://learn.microsoft.com/en-us/windows/win32/api/fileapi/nf-fileapi-createfilew, letta il
/// 31/12/2026): «the file is to be deleted immediately after all of its handles are closed».
fn prova_di_scrittura(cartella: &Path, esiste: &dyn Fn(&Path) -> io::Result<bool>) -> Result<(), String> {
    use std::io::Write;
    let non_si_scrive = || "In questa cartella non si riesce a scrivere.".to_owned();
    let nome = format!(".isola-prova-{}.tmp", a_caso().ok_or_else(non_si_scrive)?);
    let file = cartella.join(&nome);
    let mut aperto = File::options()
        .write(true)
        .create_new(true)
        .access_mode(GENERIC_WRITE.0 | win::DELETE.0)
        .share_mode((win::FILE_SHARE_READ | win::FILE_SHARE_DELETE).0)
        .custom_flags(win::FILE_FLAG_DELETE_ON_CLOSE.0)
        .open(&file)
        .map_err(|_| non_si_scrive())?;
    let scritto = aperto.write_all(b"isola").and_then(|()| aperto.sync_all());
    drop(aperto);
    // Un antivirus può tenerlo per un attimo.
    let fino = Instant::now() + Duration::from_secs(1);
    while !matches!(esiste(&file), Ok(false)) {
        if Instant::now() >= fino {
            return Err(format!("In questa cartella isola non riesce a togliere i file. C'è rimasto quello di prova, «{nome}» in «{}»: puoi eliminarlo tu.", cartella.display()));
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    scritto.map_err(|_| non_si_scrive())
}

#[cfg(test)]
mod tests {
    use super::super::prove::{giunzione, nomi, Banco};
    use super::*;
    use std::path::PathBuf;

    /// Una configurazione con una cosa per tipo, tutta nella cartella temporanea.
    fn completa(b: &Banco) -> ConfigDisco {
        ConfigDisco {
            guarda: vec![b.cartella("scaricati"), b.cartella("scrivania")],
            escluse: vec![b.cartella("privata"), b.cartella("lunga da scrivere")],
            cloud: vec![b.cartella("nuvola")],
            destinazioni: vec![Destinazione { id: "uno".into(), nome: "Archivio".into(), percorso: b.cartella("archivio"), volume: b.volume.borrow().clone(), extra: Extra::new() }],
            ..ConfigDisco::di_serie(b)
        }
    }

    fn leggi_qui(b: &Banco) -> Lettura {
        leggi_con(&b.dati(), true, b)
    }

    /// Scrive solo `disco.json`, come farebbe un altro programma.
    fn da_fuori(b: &Banco, c: &ConfigDisco) {
        fs::write(b.dati().join(FILE), serde_json::to_vec(c).unwrap()).unwrap();
    }

    /// Che riduzioni risultano cambiando `disco.json` da fuori. Il file non si tocca, e isola resta ferma finché non si sceglie.
    #[track_caller]
    fn ridotta(cambia: impl FnOnce(&Banco, &mut ConfigDisco)) -> Vec<Riduzione> {
        let b = Banco::nuovo();
        let mut c = completa(&b);
        salva(&b.dati(), &c).unwrap();
        cambia(&b, &mut c);
        da_fuori(&b, &c);
        let prima = fs::read(b.dati().join(FILE)).unwrap();
        let r = match leggi_qui(&b) {
            Lettura::Pronta(letta) => {
                assert_eq!(letta, c);
                vec![]
            }
            Lettura::Ferma(MotivoFermo::Ridotta(r)) => r,
            altro => panic!("{altro:?}"),
        };
        assert_eq!(fs::read(b.dati().join(FILE)).unwrap(), prima);
        r
    }

    #[test]
    fn mai_configurato_non_scrive_niente() {
        let b = Banco::nuovo();
        assert_eq!(leggi_con(&b.dati(), false, &b), Lettura::MaiConfigurato);
        assert!(nomi(&b.dati()).is_empty());
    }

    #[test]
    fn manca_dopo_la_prima_accensione() {
        let b = Banco::nuovo();
        assert_eq!(leggi_qui(&b), Lettura::Ferma(MotivoFermo::Manca));
        assert!(nomi(&b.dati()).is_empty());
        // Anche se `assistente.json` se n'è dimenticato: la confermata dice che c'era.
        salva(&b.dati(), &completa(&b)).unwrap();
        fs::remove_file(b.dati().join(FILE)).unwrap();
        assert_eq!(leggi_con(&b.dati(), false, &b), Lettura::Ferma(MotivoFermo::Manca));
        assert_eq!(nomi(&b.dati()), [CONFERMATA]);
    }

    /// Se `assistente.json` riparte di serie, la guida non deve coprire le escluse che ci sono.
    #[test]
    fn i_file_valgono_piu_del_segno() {
        let b = Banco::nuovo();
        let c = completa(&b);
        salva(&b.dati(), &c).unwrap();
        assert_eq!(leggi_con(&b.dati(), false, &b), Lettura::Pronta(c));
        fs::write(b.dati().join(FILE), "{").unwrap();
        assert_eq!(leggi_con(&b.dati(), false, &b), Lettura::Ferma(MotivoFermo::Illeggibile));
    }

    #[test]
    fn salvata_e_riletta() {
        let b = Banco::nuovo();
        let mut c = completa(&b);
        c.categorie[0].sotto = r"Carte\Da leggere".into();
        salva(&b.dati(), &c).unwrap();
        assert_eq!(leggi_qui(&b), Lettura::Pronta(c.clone()));
        // Con ciò che qualche editor mette in testa.
        fs::write(b.dati().join(FILE), format!("\u{feff}{}", serde_json::to_string(&c).unwrap())).unwrap();
        assert_eq!(leggi_qui(&b), Lettura::Pronta(c));
    }

    /// Ciò che non si capisce ferma, resta com'è, e nemmeno un salvataggio lo copre.
    #[test]
    fn illeggibile_non_si_riscrive() {
        let b = Banco::nuovo();
        let c = completa(&b);
        let intero = serde_json::to_value(&c).unwrap();
        let con = |cambia: &dyn Fn(&mut serde_json::Value)| {
            let mut v = intero.clone();
            cambia(&mut v);
            v.to_string()
        };
        let mut casi = vec![String::new(), "{".into(), "[]".into(), "null".into(), "{}".into(), r#"{"versione":1}"#.into(), "\u{0}\u{0}".into()];
        // Mai di serie: un elenco che non si legge sembrerebbe vuoto.
        for campo in ["versione", "guarda", "escluse", "cloud", "destinazioni", "categorie", "copie", "soglie", "quando"] {
            casi.push(con(&|v| drop(v.as_object_mut().unwrap().remove(campo))));
            casi.push(con(&|v| v[campo] = "testo".into()));
        }
        casi.push(con(&|v| v["escluse"][0] = 3.into()));
        casi.push(con(&|v| v["versione"] = 0.into()));
        // La stessa chiave due volte.
        casi.push(intero.to_string().replacen('{', r#"{"escluse":[],"#, 1));
        // Due destinazioni con lo stesso nome interno, o senza.
        casi.push(con(&|v| v["destinazioni"] = vec![v["destinazioni"][0].clone(); 2].into()));
        casi.push(con(&|v| v["destinazioni"][0]["id"] = "".into()));
        // Una sottocartella che esce dalla destinazione.
        for fuori in ["..", r"a\..\..\b", r"C:\altrove", r"\altrove", "a/b", r"\\server\x", "C:altrove"] {
            casi.push(con(&|v| v["categorie"][0]["sotto"] = fuori.into()));
        }
        for caso in casi {
            salva(&b.dati(), &c).unwrap();
            fs::write(b.dati().join(FILE), &caso).unwrap();
            assert_eq!(leggi_qui(&b), Lettura::Ferma(MotivoFermo::Illeggibile), "{caso}");
            assert!(salva(&b.dati(), &c).is_err());
            assert_eq!(fs::read_to_string(b.dati().join(FILE)).unwrap(), caso);
            assert_eq!(nomi(&b.dati()), [CONFERMATA, FILE]);
            sostituisci(&b.dati(), &c).unwrap();
        }
        assert_eq!(leggi_qui(&b), Lettura::Pronta(c));
    }

    #[test]
    fn versione_futura() {
        let b = Banco::nuovo();
        let c = completa(&b);
        salva(&b.dati(), &c).unwrap();
        // Il resto può avere una forma che non conosciamo.
        let nuova = r#"{"versione":2,"escluse":{"altra":"forma"}}"#;
        fs::write(b.dati().join(FILE), nuova).unwrap();
        assert_eq!(leggi_qui(&b), Lettura::Ferma(MotivoFermo::VersioneNuova));
        assert!(salva(&b.dati(), &c).is_err());
        assert_eq!(fs::read_to_string(b.dati().join(FILE)).unwrap(), nuova);
    }

    #[test]
    fn esclusa_tolta() {
        assert_eq!(ridotta(|_, c| drop(c.escluse.remove(0))).len(), 1);
        let mut tolta = String::new();
        let r = ridotta(|_, c| tolta = c.escluse.remove(0));
        assert_eq!(r, [Riduzione::EsclusaTolta(tolta)]);
        // Passata nel cloud, si leggerebbe.
        assert!(matches!(ridotta(|_, c| { let e = c.escluse.remove(0); c.cloud.push(e) })[..], [Riduzione::EsclusaTolta(_)]));
    }

    #[test]
    fn cloud_tolto() {
        assert!(matches!(ridotta(|_, c| c.cloud.clear())[..], [Riduzione::CloudTolto(_)]));
    }

    #[test]
    fn guardata_aggiunta() {
        let mut nuova = String::new();
        let r = ridotta(|b, c| {
            nuova = b.cartella("altra");
            c.guarda.push(nuova.clone());
        });
        assert_eq!(r, [Riduzione::GuardataAggiunta(nuova)]);
        // Anche se non c'è ancora: domani potrebbe portare ovunque.
        assert!(matches!(ridotta(|b, c| c.guarda.push(b.percorso("scaricati/domani")))[..], [Riduzione::GuardataAggiunta(_)]));
        assert_eq!(ridotta(|_, c| c.guarda.truncate(1)), []);
    }

    #[test]
    fn destinazione_nuova_o_cambiata() {
        let nuova = |c: &ConfigDisco| Destinazione { id: "due".into(), ..c.destinazioni[0].clone() };
        assert!(matches!(ridotta(|_, c| c.destinazioni.push(nuova(c)))[..], [Riduzione::DestinazioneNuova { .. }]));
        assert!(matches!(ridotta(|b, c| c.destinazioni[0].percorso = b.cartella("altrove"))[..], [Riduzione::DestinazioneCambiata { .. }]));
        assert!(matches!(ridotta(|_, c| c.destinazioni[0].volume = "altro".into())[..], [Riduzione::DestinazioneCambiata { .. }]));
        assert!(matches!(ridotta(|_, c| c.destinazioni[0].nome = "Altro".into())[..], [Riduzione::DestinazioneCambiata { .. }]));
        assert_eq!(ridotta(|_, c| c.destinazioni.clear()), []);
    }

    #[test]
    fn meno_copie() {
        assert_eq!(ridotta(|_, c| c.copie = 1), [Riduzione::MenoCopie { erano: 2, sono: 1 }]);
        assert_eq!(ridotta(|_, c| c.copie = 3), []);
        // Sotto il minimo vale il minimo: resta una riduzione.
        let b = Banco::nuovo();
        let c = completa(&b);
        salva(&b.dati(), &c).unwrap();
        da_fuori(&b, &ConfigDisco { copie: 0, ..c });
        assert_eq!(leggi_qui(&b), Lettura::Ferma(MotivoFermo::Ridotta(vec![Riduzione::MenoCopie { erano: 2, sono: 1 }])));
    }

    #[test]
    fn aggiungere_un_esclusa_da_fuori_non_ferma() {
        assert_eq!(ridotta(|b, c| c.escluse.push(b.cartella("altra"))), []);
        assert_eq!(ridotta(|b, c| c.cloud.push(b.cartella("altra"))), []);
        assert_eq!(ridotta(|b, c| c.escluse.push(b.percorso("non ancora"))), []);
    }

    /// Lo stesso posto scritto in un altro modo non è una riduzione.
    #[test]
    fn stesso_posto_scritto_diverso() {
        assert_eq!(ridotta(|_, c| for p in c.escluse.iter_mut().chain(&mut c.cloud).chain(&mut c.guarda) {
            *p = format!(r"{}\", p.to_uppercase());
        }), []);
        assert_eq!(ridotta(|b, c| {
            giunzione(&b.percorso("strada"), &c.escluse[0]);
            c.escluse[0] = b.percorso("strada");
        }), []);
        // Il nome corto, se il disco li fa.
        assert_eq!(ridotta(|_, c| if let Some(corto) = crate::sistema::percorso::percorso_corto(Path::new(&c.escluse[1])) {
            c.escluse[1] = corto.to_str().unwrap().into();
        }), []);
        // Una cartella sparita si riconosce da com'è scritta.
        assert_eq!(ridotta(|_, c| {
            fs::remove_dir(&c.escluse[0]).unwrap();
            c.escluse[0] = c.escluse[0].to_uppercase();
        }), []);
    }

    /// E un posto diverso non passa per lo stesso.
    #[test]
    fn riduzione_nascosta_dietro_la_scrittura() {
        for altra in ["privat", "privata/dentro", "privata2"] {
            let r = ridotta(|b, c| c.escluse[0] = b.cartella(altra));
            assert!(matches!(r[..], [Riduzione::EsclusaTolta(_)]), "{altra}");
        }
        // Una strada che ora porta altrove.
        let r = ridotta(|b, c| {
            giunzione(&b.percorso("strada"), &b.cartella("altra"));
            c.escluse[0] = b.percorso("strada");
        });
        assert!(matches!(r[..], [Riduzione::EsclusaTolta(_)]));
        // Scritta come non si può leggere.
        let r = ridotta(|_, c| c.escluse[0] = c.escluse[0].replace('\\', "/"));
        assert!(matches!(r[..], [Riduzione::EsclusaTolta(_)]));
        // Percorsi in rete: non si cercano, e non sono quelli di prima.
        let r = ridotta(|_, c| (c.escluse[0], c.escluse[1]) = (r"R:\a".into(), r"\\server\a".into()));
        assert_eq!(r.len(), 2);
    }

    #[test]
    fn soglie_nei_limiti() {
        let b = Banco::nuovo();
        let c = completa(&b);
        salva(&b.dati(), &c).unwrap();
        let mut v = serde_json::to_value(&c).unwrap();
        for (scritto, kb, percento) in [(serde_json::json!(0), 1, 1), (serde_json::json!(-5), 1, 1), (serde_json::json!(1e30), 1024 * 1024, 50), (serde_json::json!(20), 20, 20)] {
            v["soglie"] = serde_json::json!({ "doppioniKb": scritto, "spazioPercento": scritto });
            fs::write(b.dati().join(FILE), v.to_string()).unwrap();
            let Lettura::Pronta(letta) = leggi_qui(&b) else { panic!("non è una riduzione") };
            assert_eq!((letta.soglie.doppioni_kb, letta.soglie.spazio_percento), (kb, percento));
        }
    }

    #[test]
    fn campi_sconosciuti_conservati() {
        let b = Banco::nuovo();
        let mut v = serde_json::to_value(completa(&b)).unwrap();
        for dove in ["", "/destinazioni/0", "/categorie/0", "/soglie", "/quando"] {
            v.pointer_mut(dove).unwrap()["domani"] = serde_json::json!({ "a": [1, "due"] });
        }
        for f in [FILE, CONFERMATA] {
            fs::write(b.dati().join(f), v.to_string()).unwrap();
        }
        let Lettura::Pronta(c) = leggi_qui(&b) else { panic!() };
        salva(&b.dati(), &c).unwrap();
        for f in [FILE, CONFERMATA] {
            assert_eq!(serde_json::from_slice::<serde_json::Value>(&fs::read(b.dati().join(f)).unwrap()).unwrap(), v);
        }
    }

    #[test]
    fn scrittura_atomica() {
        let b = Banco::nuovo();
        let c = completa(&b);
        salva(&b.dati(), &c).unwrap();
        assert_eq!(nomi(&b.dati()), [CONFERMATA, FILE], "nessun temporaneo");
        let prima = fs::read(b.dati().join(FILE)).unwrap();
        // Il temporaneo non si può creare: resta tutto com'era.
        let tmp = b.dati().join(format!("{FILE}.tmp"));
        fs::create_dir(&tmp).unwrap();
        assert!(salva(&b.dati(), &ConfigDisco { copie: 3, ..c.clone() }).is_err());
        for f in [FILE, CONFERMATA] {
            assert_eq!(fs::read(b.dati().join(f)).unwrap(), prima);
        }
        fs::remove_dir(&tmp).unwrap();
        // Una che poi non si leggerebbe non si salva.
        assert!(salva(&b.dati(), &ConfigDisco { versione: 2, ..c }).is_err());
        assert_eq!(fs::read(b.dati().join(FILE)).unwrap(), prima);
    }

    /// Isola si ferma dopo la prima delle due scritture: una protezione tolta non passa per confermata.
    #[test]
    fn arresto_fra_le_due_scritture() {
        let b = Banco::nuovo();
        let c = completa(&b);
        salva(&b.dati(), &c).unwrap();
        fs::create_dir(b.dati().join(format!("{CONFERMATA}.tmp"))).unwrap();
        let meno = ConfigDisco { escluse: vec![], ..c.clone() };
        assert!(salva(&b.dati(), &meno).is_err());
        assert!(matches!(leggi_qui(&b), Lettura::Ferma(MotivoFermo::Ridotta(r)) if r.len() == 2));
        // Al primo salvataggio la confermata non c'è ancora.
        fs::remove_file(b.dati().join(CONFERMATA)).unwrap();
        assert_eq!(leggi_qui(&b), Lettura::Ferma(MotivoFermo::NonConfermata));
    }

    #[test]
    fn confermata_che_non_si_legge() {
        let b = Banco::nuovo();
        salva(&b.dati(), &completa(&b)).unwrap();
        for rotta in ["", "{", r#"{"versione":2}"#] {
            fs::write(b.dati().join(CONFERMATA), rotta).unwrap();
            assert_eq!(leggi_qui(&b), Lettura::Ferma(MotivoFermo::NonConfermata), "{rotta}");
            assert!(torna_indietro(&b.dati()).is_err());
        }
    }

    #[test]
    fn confermare_o_tornare_indietro() {
        let b = Banco::nuovo();
        let c = completa(&b);
        salva(&b.dati(), &c).unwrap();
        let meno = ConfigDisco { escluse: vec![], ..c.clone() };
        da_fuori(&b, &meno);
        let Lettura::Ferma(visto) = leggi_qui(&b) else { panic!() };
        // Mentre la persona leggeva è cambiata ancora: ciò che ha visto non vale più.
        da_fuori(&b, &ConfigDisco { copie: 1, ..meno.clone() });
        assert!(conferma(&b.dati(), &visto, &b).is_err());
        assert!(matches!(leggi_qui(&b), Lettura::Ferma(MotivoFermo::Ridotta(_))));
        da_fuori(&b, &meno);
        assert_eq!(conferma(&b.dati(), &visto, &b).unwrap(), meno);
        assert_eq!(leggi_qui(&b), Lettura::Pronta(meno.clone()));
        assert!(conferma(&b.dati(), &visto, &b).is_err(), "non c'è più niente da confermare");
        for rovina in ["{", r#"{"versione":2}"#] {
            fs::write(b.dati().join(FILE), rovina).unwrap();
            assert_eq!(torna_indietro(&b.dati()).unwrap(), meno);
            assert_eq!(leggi_qui(&b), Lettura::Pronta(meno.clone()));
        }
        fs::remove_file(b.dati().join(CONFERMATA)).unwrap();
        conferma(&b.dati(), &MotivoFermo::NonConfermata, &b).unwrap();
        assert_eq!(leggi_qui(&b), Lettura::Pronta(meno));
    }

    #[test]
    fn di_serie_senza_destinazioni() {
        let mut b = Banco::nuovo();
        for (nota, dove) in [("Download", "utente/scaricati"), ("Desktop", "utente/scrivania"), ("Documenti", "utente/scrivania")] {
            let p = b.cartella(dove);
            b.note.insert(nota, p.into());
        }
        // Una che non c'è e una in rete non si propongono: il motore rifiuterebbe tutto.
        b.note.insert("Immagini", b.percorso("manca").into());
        b.note.insert("Video", r"R:\video".into());
        let c = ConfigDisco::di_serie(&b);
        assert_eq!(c.guarda, [b.percorso("utente/scaricati"), b.percorso("utente/scrivania")]);
        assert!(c.escluse.is_empty() && c.cloud.is_empty() && c.destinazioni.is_empty() && c.coerente());
        assert!(c.categorie.iter().all(|c| c.destinazione.is_none()));
        assert_eq!(c.categorie.iter().map(|c| c.nome.as_str()).collect::<Vec<_>>(), ["Documenti", "Foto", "Video", "Musica", "Programmi", "Altro"]);
        assert_eq!((c.copie, c.soglie.doppioni_kb, c.soglie.spazio_percento), (2, 100, 15));
        // Un'estensione sta in una categoria sola.
        let mut tutte: Vec<_> = c.categorie.iter().flat_map(|c| &c.estensioni).collect();
        let quante = tutte.len();
        tutte.sort();
        tutte.dedup();
        assert_eq!(tutte.len(), quante);
    }

    #[test]
    fn cartelle_delicate_consigliate() {
        let mut b = Banco::nuovo();
        let utente = b.cartella("persone/utente");
        b.note.insert("Utente", utente.clone().into());
        b.cartella("persone/utente/.ssh");
        b.cartella("persone/utente/.kube");
        b.cartella("persone/utente/foto");
        fs::write(b.percorso("persone/utente/.aws"), "un file").unwrap();
        let attese = [b.percorso("persone/utente/.ssh"), b.percorso("persone/utente/.kube")];
        for tutta in [utente.clone(), utente.to_uppercase(), b.percorso("persone")] {
            assert_eq!(escluse_consigliate(&tutta, &b), attese, "{tutta}");
        }
        for parte in [b.percorso("persone/utente/foto"), b.cartella("altro"), b.percorso("manca"), r"R:\".into()] {
            assert!(escluse_consigliate(&parte, &b).is_empty(), "{parte}");
        }
    }

    #[test]
    fn destinazione_valida() {
        let b = Banco::nuovo();
        let c = completa(&b);
        b.cartella("nuova");
        let d = valida_destinazione(&format!(r"{}\", b.percorso("nuova").to_uppercase()), &c, &b).unwrap();
        assert_eq!((d.nome.as_str(), d.percorso.as_str(), d.volume), ("nuova", b.percorso("nuova").as_str(), b.volume.borrow().clone()));
        assert!(nomi(Path::new(&b.percorso("nuova"))).is_empty());
        assert_ne!(valida_destinazione(&d.percorso, &c, &b).unwrap().id, d.id);
    }

    #[test]
    fn destinazione_rifiutata() {
        let b = Banco::nuovo();
        let c = ConfigDisco { guarda: vec![b.cartella("grande/scaricati"), b.percorso("altra/sparita")], ..completa(&b) };
        for nome in ["cloud-finto/a", "chissa", "nuvola/a", "sistema-finto/a", "progetto/.git", "progetto/a", "privata/a", "fat", "montato", "altra"] {
            b.cartella(nome);
        }
        fs::write(b.percorso("file"), "x").unwrap();
        giunzione(&b.percorso("strada"), &b.percorso("privata"));
        let mut frasi = Vec::new();
        for (gruppo, inizio) in [
            (vec![r"\\server\cartella".to_owned(), r"R:\cartella".into()], "Per ora solo cartelle su questo PC. Questa è in rete"),
            (vec![r"E:\cartella".into(), b.percorso("fat")], "Per ora solo cartelle su questo PC. Questa è su un disco"),
            (vec![b.percorso("cloud-finto/a"), b.percorso("chissa"), b.percorso("nuvola/a")], "Questa cartella è sincronizzata"),
            (vec![b.percorso("sistema-finto/a"), b.percorso("progetto/a")], "Qui isola non mette file"),
            (vec![b.percorso("privata/a"), b.percorso("privata"), b.percorso("strada/a")], "Questa cartella è dentro una che hai escluso"),
            (vec![b.percorso("grande"), b.percorso("grande/scaricati"), b.percorso("altra")], "Questa cartella contiene «"),
            (vec![b.percorso("manca"), b.percorso("file")], "Questa cartella non c'è"),
            (vec!["cartella".into(), "C:/a".into(), r"C:\a\..\b".into(), String::new()], "Questa cartella non si può usare"),
        ] {
            for dove in gruppo {
                let frase = valida_destinazione(&dove, &c, &b).unwrap_err();
                assert!(frase.starts_with(inizio), "{dove}: {frase}");
                if Path::new(&dove).is_dir() {
                    assert!(!nomi(Path::new(&dove)).iter().any(|n| n.contains("prova")), "{dove}");
                }
            }
            frasi.push(inizio);
        }
        frasi.dedup();
        assert_eq!(frasi.len(), 8);
        assert!(valida_destinazione(&b.percorso("montato"), &c, &b).is_err());
        assert!(!Path::new(&b.percorso("manca")).exists(), "non si crea");
        // Se la colpa è di un'esclusa sparita, lo si dice.
        let c = ConfigDisco { escluse: vec![b.percorso("sparita")], ..c };
        b.cartella("nuova");
        assert!(valida_destinazione(&b.percorso("nuova"), &c, &b).unwrap_err().contains("sparita"));
    }

    #[test]
    fn destinazione_dentro_una_guardata_ammessa() {
        let b = Banco::nuovo();
        let c = completa(&b);
        b.cartella("scaricati/ordinati");
        assert!(valida_destinazione(&b.percorso("scaricati/ordinati"), &c, &b).is_ok());
    }

    #[test]
    fn file_di_prova_sempre_tolto() {
        let b = Banco::nuovo();
        let dove = PathBuf::from(b.cartella("nuova"));
        let visto = std::cell::RefCell::new(None);
        // Lo tiene aperto un altro: finché non lo lascia c'è ancora.
        let tenuto = std::cell::RefCell::new(None);
        prova_di_scrittura(&dove, &|p| {
            assert!(visto.borrow().is_none() || visto.borrow().as_deref() == Some(p));
            visto.replace(Some(p.to_owned()));
            tenuto.replace(None::<File>);
            disco::sistema::esiste(p)
        })
        .unwrap();
        assert!(visto.borrow().as_ref().unwrap().starts_with(&dove));
        assert!(nomi(&dove).is_empty());
        // Se non si riesce a sapere che non c'è più, la destinazione si rifiuta e si dice dov'è.
        for non_va in [|| Ok(true), || Err(io::ErrorKind::PermissionDenied.into())] {
            let frase = prova_di_scrittura(&dove, &|_| non_va()).unwrap_err();
            assert!(frase.contains(".isola-prova-") && frase.contains(dove.to_str().unwrap()), "{frase}");
            assert!(nomi(&dove).is_empty());
        }
        assert!(prova_di_scrittura(&dove.join("manca"), &|_| Ok(false)).unwrap_err().contains("scrivere"));
    }

    #[test]
    fn volume_scambiato() {
        let b = Banco::nuovo();
        let c = completa(&b);
        b.cartella("nuova");
        let d = valida_destinazione(&b.percorso("nuova"), &c, &b).unwrap();
        assert!(presente(&d, &b));
        let suo = b.volume.borrow().clone();
        for altro in ["{guid-inventato} 0000ABCE", "{guid-diverso} 0000ABCD"] {
            b.volume.replace(altro.into());
            assert!(!presente(&d, &b), "{altro}");
        }
        b.volume.replace(suo);
        assert!(presente(&d, &b));
        // Una cartella sparita, o che ora porta altrove.
        fs::remove_dir(&d.percorso).unwrap();
        assert!(!presente(&d, &b));
        giunzione(&d.percorso, &b.cartella("altrove"));
        assert!(!presente(&d, &b));
    }

    #[test]
    fn debug_senza_percorsi() {
        let segreto = || "segreto".to_owned();
        let d = Destinazione { id: segreto(), nome: segreto(), percorso: segreto(), volume: segreto(), extra: Extra::new() };
        let c = ConfigDisco { guarda: vec![segreto()], escluse: vec![segreto()], cloud: vec![segreto()], destinazioni: vec![d.clone()], ..ConfigDisco::di_serie(&Banco::nuovo()) };
        let categoria = Categoria { id: segreto(), nome: segreto(), estensioni: vec![segreto()], destinazione: Some(segreto()), sotto: segreto(), extra: Extra::new() };
        let r = vec![
            Riduzione::EsclusaTolta(segreto()),
            Riduzione::CloudTolto(segreto()),
            Riduzione::GuardataAggiunta(segreto()),
            Riduzione::DestinazioneNuova { nome: segreto(), percorso: segreto() },
            Riduzione::DestinazioneCambiata { nome: segreto(), percorso: segreto() },
        ];
        let testo = format!("{d:?} {categoria:?} {:?} {:?}", Lettura::Pronta(c), Lettura::Ferma(MotivoFermo::Ridotta(r)));
        assert!(!testo.contains("segreto"), "{testo}");
    }
}
