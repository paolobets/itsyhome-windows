//! La configurazione dell'agente disco (`disco.json`), e la prova di una destinazione prima di salvarla.
//!
//! Dalla configurazione dipendono le protezioni: perciò qui, al contrario di `assistente.json`, **ciò che non si capisce non
//! vale mai come di serie**. Un file che manca, rovinato, incompleto o di una versione più nuova ferma il modulo e resta
//! com'è. Solo i numeri fuori misura si riportano nei limiti.
//!
//! Accanto c'è `disco-confermata.json`, l'ultima configurazione confermata (D10), con il posto dove portava ogni percorso: se
//! qualcuno riduce una protezione da fuori, o una strada porta altrove, le due non tornano e il modulo si ferma finché la
//! persona non conferma o torna indietro. Si scrive sempre prima `disco.json`: un arresto in mezzo lascia la confermata
//! vecchia. Dopo una riduzione al più si chiede una conferma di troppo; dopo un'aggiunta la rimette al passo
//! [`allinea_confermata`], che va chiamata appena si è letto.
//!
//! Leggere non scrive mai niente.

use std::collections::BTreeMap;
use std::fmt;
use std::fs::{self, File};
use std::io;
use std::os::windows::fs::OpenOptionsExt;
use std::path::Path;
use std::time::{Duration, Instant};

use casa_core::config::{leggi_riprovando, scrivi_atomico, Extra};
use disco::perimetro::{adatto, componenti, risolto, Componenti, Perimetro};
use disco_azioni::luogo::{arrivo, Luoghi};
use disco_protocollo::azioni::Motivo;
use disco_protocollo::{Quale, Richiesta};
use serde::{Deserialize, Deserializer, Serialize};
use windows::Win32::Foundation::GENERIC_WRITE;
use windows::Win32::Storage::FileSystem as win;

use super::{richiesta, CartellaNota, Sistema};

const FILE: &str = "disco.json";
const CONFERMATA: &str = "disco-confermata.json";
/// Le copie di una `disco.json` che non si capisce, di una che si legge ma è cambiata da fuori, e della confermata che si
/// sostituisce ricominciando.
const ROTTO: &str = "disco.json.rotto";
const CAMBIATO: &str = "disco.json.cambiato";
const DI_PRIMA: &str = "disco-confermata.json.prima";
/// La versione del formato che si scrive e si legge.
const VERSIONE: u32 = 1;

const COPIE: (u8, u8) = (1, 3);
pub const DOPPIONI_KB: (u32, u32) = (1, 1024 * 1024);
/// Oltre la metà del disco l'avviso di spazio sarebbe sempre acceso.
pub const SPAZIO_PERCENTO: (u8, u8) = (1, 50);
pub const MINUTI: (u16, u16) = (1, 240);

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

#[derive(Clone, PartialEq, Serialize, Deserialize)]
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

/// Quando può partire il giro di ogni giorno (spec §5, D11, R37).
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Quando {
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

impl fmt::Debug for Soglie {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Soglie").field("doppioni_kb", &self.doppioni_kb).field("spazio_percento", &self.spazio_percento).finish_non_exhaustive()
    }
}

impl fmt::Debug for Quando {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Quando")
            .field("inattivo_minuti", &self.inattivo_minuti)
            .field("solo_a_corrente", &self.solo_a_corrente)
            .finish_non_exhaustive()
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
            quando: Quando { inattivo_minuti: 10, solo_a_corrente: true, extra: Extra::new() },
            extra: Extra::new(),
        }
    }

    /// Tutti i suoi percorsi.
    fn percorsi(&mut self) -> impl Iterator<Item = &mut String> {
        self.guarda.iter_mut().chain(&mut self.escluse).chain(&mut self.cloud).chain(self.destinazioni.iter_mut().map(|d| &mut d.percorso))
    }

    /// Se si può usare senza dubbi: ogni `id` indica una cosa sola, e nessuna sottocartella esce dalla sua destinazione.
    fn coerente(&self) -> bool {
        let unici = |id: Vec<&String>| id.iter().enumerate().all(|(i, uno)| !uno.is_empty() && !id[..i].contains(uno));
        self.versione == VERSIONE
            && unici(self.destinazioni.iter().map(|d| &d.id).collect())
            && unici(self.categorie.iter().map(|c| &c.id).collect())
            && self.categorie.iter().all(|c| sotto_valida(&c.sotto))
    }
}

/// Se una sottocartella resta dentro la sua destinazione. Le regole dei nomi sono quelle di un percorso intero; `join`
/// butterebbe via la destinazione, se `sotto` ne fosse uno.
pub fn sotto_valida(sotto: &str) -> bool {
    sotto.is_empty() || !sotto.starts_with('\\') && componenti(Path::new(&format!(r"C:\{sotto}"))).is_some()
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
    Pronta(Letta),
    /// Nessun giro e nessuna azione finché la persona non sceglie. Per [`conferma`] serve ciò che ha visto.
    Ferma(MotivoFermo, Visto),
}

/// Una configurazione che si può usare, con ciò che si è visto confrontandola.
#[derive(Clone, PartialEq)]
pub struct Letta {
    config: ConfigDisco,
    /// Dove portano i percorsi e, per quelli che non si trovano, dove portavano quando si è confermato.
    veri: Veri,
    /// Solo dove portano adesso.
    oggi: Veri,
    /// La confermata dice già le stesse cose.
    allineata: bool,
    visto: Visto,
}

impl fmt::Debug for Letta {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Letta").field("config", &self.config).field("allineata", &self.allineata).finish_non_exhaustive()
    }
}

impl Letta {
    pub fn config(&self) -> &ConfigDisco {
        &self.config
    }

    /// Per sapere, prima di salvare una modifica, se è ancora ciò che la persona aveva davanti.
    pub fn visto(&self) -> &Visto {
        &self.visto
    }

    /// Dove porta ogni cartella da guardare, nel loro ordine, com'era al confronto: si legge solo lì. `None` = non si trova.
    pub fn guarda(&self) -> Vec<Option<&str>> {
        self.config.guarda.iter().map(|p| self.oggi.get(p).map(String::as_str)).collect()
    }
}

/// Le cartelle protette da mandare al motore e alle azioni, `Rimetti` compreso: vedi [`protezioni`].
#[derive(Clone, PartialEq, Eq)]
pub struct Protezioni {
    pub escluse: Protette,
    pub cloud: Protette,
}

/// Prima i testi della configurazione, nel loro ordine, poi i posti in più dove portavano.
#[derive(Clone, PartialEq, Eq)]
pub struct Protette {
    pub percorsi: Vec<String>,
    /// Per ognuno dei posti in più, da quale testo viene.
    origini: Vec<usize>,
}

impl fmt::Debug for Protezioni {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Protezioni").field("escluse", &self.escluse).field("cloud", &self.cloud).finish()
    }
}

impl fmt::Debug for Protette {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Protette").field(&self.percorsi.len()).finish()
    }
}

impl Protette {
    fn nuove(testi: &[String], veri: Option<&Veri>) -> Self {
        let mut noti: Vec<Componenti> = testi.iter().filter_map(|t| componenti(Path::new(t))).collect();
        let (mut percorsi, mut origini) = (testi.to_vec(), Vec::new());
        for (i, vero) in testi.iter().enumerate().filter_map(|(i, t)| Some((i, veri?.get(t)?))) {
            let Some(posto) = componenti(Path::new(vero)).filter(|p| !noti.contains(p)) else { continue };
            noti.push(posto);
            percorsi.push(vero.clone());
            origini.push(i);
        }
        Self { percorsi, origini }
    }

    /// Quale voce della configurazione indica un posto in questo elenco, come quello di un [`Quale`](disco_protocollo::Quale).
    pub fn voce(&self, indice: usize) -> Option<usize> {
        let testi = self.percorsi.len() - self.origini.len();
        if indice < testi { Some(indice) } else { self.origini.get(indice - testi).copied() }
    }
}

/// Le escluse e le cartelle nel cloud da far rispettare: una protezione vale dove porta oggi, perché c'è il suo testo, e dove
/// portava quando è stata confermata. Una che non si trova resta nell'elenco: il motore rifiuta, e lo si dice. `c` può avere
/// modifiche non ancora salvate; `letta` manca solo se non si è mai configurato niente.
pub fn protezioni(c: &ConfigDisco, letta: Option<&Letta>) -> Protezioni {
    let veri = letta.map(|l| &l.veri);
    Protezioni { escluse: Protette::nuove(&c.escluse, veri), cloud: Protette::nuove(&c.cloud, veri) }
}

/// Per ogni percorso di una configurazione, com'è scritto, dove portava. Quelli che non si trovavano non ci sono.
type Veri = BTreeMap<String, String>;

/// Ciò che c'è in `disco-confermata.json`.
#[derive(PartialEq, Serialize, Deserialize)]
struct Confermata {
    versione: u32,
    config: ConfigDisco,
    veri: Veri,
}

/// Il contenuto di `disco.json`, e dove portavano i suoi percorsi, quando lo si è mostrato alla persona.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct Visto(String);

impl fmt::Debug for Visto {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Visto")
    }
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
    /// Con ciò che c'è adesso, da mostrare.
    NonConfermata(Box<ConfigDisco>),
}

/// Una protezione in meno rispetto all'ultima configurazione scritta da isola, coi percorsi com'erano scritti.
#[derive(Clone, PartialEq, Eq)]
pub enum Riduzione {
    EsclusaTolta(String),
    CloudTolto(String),
    /// L'esclusa è ancora nell'elenco, ma ora porta in un altro posto: quello di prima non è più protetto.
    EsclusaAltrove(Girata),
    /// Lo stesso per una cartella nel cloud.
    CloudAltrove(Girata),
    GuardataAggiunta(String),
    DestinazioneNuova { nome: String, percorso: String },
    DestinazioneCambiata { nome: String, percorso: String },
    MenoCopie { erano: u8, sono: u8 },
}

/// Un percorso che c'è ancora ma porta altrove.
#[derive(Clone, PartialEq, Eq)]
pub struct Girata {
    pub percorso: String,
    /// `None` se alla conferma non si trovava.
    pub portava: Option<String>,
    pub porta: String,
}

impl fmt::Debug for Riduzione {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::EsclusaTolta(_) => "EsclusaTolta",
            Self::CloudTolto(_) => "CloudTolto",
            Self::EsclusaAltrove(_) => "EsclusaAltrove",
            Self::CloudAltrove(_) => "CloudAltrove",
            Self::GuardataAggiunta(_) => "GuardataAggiunta",
            Self::DestinazioneNuova { .. } => "DestinazioneNuova",
            Self::DestinazioneCambiata { .. } => "DestinazioneCambiata",
            Self::MenoCopie { .. } => "MenoCopie",
        })
    }
}

/// Legge la configurazione da `dati`, la cartella di [`cartella_dati`](super::cartella_dati). `configurato` è
/// `disco_configurato` di `assistente.json`; se dice di no ma i file ci sono, valgono i file.
pub fn leggi_con(dati: &Path, configurato: bool, s: &dyn Sistema) -> Lettura {
    let byte = match leggi_riprovando(|| fs::read(dati.join(FILE))) {
        Ok(Some(byte)) => byte,
        Ok(None) if !configurato && matches!(dati.join(CONFERMATA).try_exists(), Ok(false)) => return Lettura::MaiConfigurato,
        Ok(None) => return Lettura::Ferma(MotivoFermo::Manca, Visto(String::new())),
        Err(_) => return Lettura::Ferma(MotivoFermo::Illeggibile, Visto(String::new())),
    };
    confronta(dati, &byte, s).0
}

/// Che cosa vale `disco.json` con questo contenuto; e, se si legge, che cosa ne dirà la confermata.
fn confronta(dati: &Path, byte: &[u8], s: &dyn Sistema) -> (Lettura, Option<Confermata>) {
    let mut c: ConfigDisco = match capisci(byte).and_then(|c: ConfigDisco| if c.coerente() { Ok(c) } else { Err(MotivoFermo::Illeggibile) }) {
        Ok(c) => c,
        Err(m) => return (Lettura::Ferma(m, visto(byte, &Veri::new())), None),
    };
    let oggi = veri_di(&mut c, s.luoghi());
    let visto = visto(byte, &oggi);
    let prima = confermata(dati);
    let veri = ricorda(&mut c, &oggi, prima.as_ref());
    let nuova = Confermata { versione: VERSIONE, config: c.clone(), veri: veri.clone() };
    let lettura = match &prima {
        None => Lettura::Ferma(MotivoFermo::NonConfermata(Box::new(c)), visto),
        Some(prima) => match riduzioni(prima, &c, &oggi) {
            r if r.is_empty() => Lettura::Pronta(Letta { config: c, veri, oggi, allineata: *prima == nuova, visto }),
            r => Lettura::Ferma(MotivoFermo::Ridotta(r), visto),
        },
    };
    (lettura, Some(nuova))
}

/// L'impronta di ciò che si mostra alla persona: il contenuto del file, e dove portano adesso i suoi percorsi.
fn visto(byte: &[u8], oggi: &Veri) -> Visto {
    let mut tutto = ring::digest::Context::new(&ring::digest::SHA256);
    tutto.update(&(byte.len() as u64).to_le_bytes());
    tutto.update(byte);
    for testo in oggi.iter().flat_map(|(a, b)| [a, b]) {
        tutto.update(&(testo.len() as u64).to_le_bytes());
        tutto.update(testo.as_bytes());
    }
    Visto(tutto.finish().as_ref().iter().map(|b| format!("{b:02x}")).collect())
}

/// Il contenuto di uno dei due file: solo intero e della versione giusta, se no perché no.
fn capisci<T: serde::de::DeserializeOwned>(byte: &[u8]) -> Result<T, MotivoFermo> {
    #[derive(Deserialize)]
    struct SoloVersione {
        versione: u32,
    }
    // Il segno che qualche editor mette in testa.
    let byte = byte.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(byte);
    let SoloVersione { versione } = serde_json::from_slice(byte).map_err(|_| MotivoFermo::Illeggibile)?;
    if versione > VERSIONE {
        return Err(MotivoFermo::VersioneNuova);
    }
    // Dai byte, non da un `Value`: di una chiave scritta due volte terrebbe l'ultima, e la prima sparirebbe in silenzio.
    serde_json::from_slice(byte).map_err(|_| MotivoFermo::Illeggibile)
}

/// L'ultima confermata, se si legge.
fn confermata(dati: &Path) -> Option<Confermata> {
    let byte = leggi_riprovando(|| fs::read(dati.join(CONFERMATA))).ok()??;
    capisci(&byte).ok().filter(|c: &Confermata| c.versione == VERSIONE && c.config.coerente())
}

/// Dove portano adesso i percorsi della configurazione.
fn veri_di(c: &mut ConfigDisco, l: &Luoghi) -> Veri {
    c.percorsi().filter_map(|p| Some((p.clone(), vera(l, Path::new(p))?.0.to_str()?.to_owned()))).collect()
}

/// Ciò che si scrive nella confermata: dove portano adesso e, per quelli che adesso non si trovano, dove portavano quando si
/// era confermato. Se no un disco staccato farebbe dimenticare che cosa si proteggeva.
fn ricorda(c: &mut ConfigDisco, oggi: &Veri, prima: Option<&Confermata>) -> Veri {
    let mut veri = oggi.clone();
    if let Some(prima) = prima {
        for p in c.percorsi().filter(|p| !oggi.contains_key(*p)) {
            let stesso = |testo: &String| testo == p || componenti(Path::new(testo)).is_some_and(|c| Some(c) == componenti(Path::new(p)));
            if let Some((_, vero)) = prima.veri.iter().find(|(testo, _)| stesso(testo)) {
                veri.insert(p.clone(), vero.clone());
            }
        }
    }
    veri
}

/// Un percorso di adesso o di quando si è confermato: com'è scritto e, se la cartella c'era, per dove portava.
struct Forma<'a> {
    testo: &'a str,
    scritta: Option<Componenti>,
    vera: Option<Componenti>,
}

impl<'a> Forma<'a> {
    fn nuova(testo: &'a str, veri: &Veri) -> Self {
        Self { testo, scritta: componenti(Path::new(testo)), vera: veri.get(testo).and_then(|v| componenti(Path::new(v))) }
    }

    /// Se questa, di adesso, è la cartella di `prima`. Conta dove porta; se adesso non si trova, com'è scritta: un disco
    /// staccato non è una riduzione. Nel dubbio non è lei, e si chiede.
    fn stessa(&self, prima: &Self) -> bool {
        match &self.vera {
            Some(v) => prima.posto() == Some(v),
            None => self.testo == prima.testo || self.scritta.is_some() && [&prima.scritta, &prima.vera].contains(&&self.scritta),
        }
    }

    /// Lo stesso, o una che la contiene: protegge almeno quanto prima.
    fn copre(&self, prima: &Self) -> bool {
        let sopra = self.vera.as_ref().zip(prima.posto()).is_some_and(|(sua, posto)| posto.starts_with(sua));
        sopra || self.stessa(prima)
    }

    /// Dove portava, o com'era scritta se allora non si trovava.
    fn posto(&self) -> Option<&Componenti> {
        self.vera.as_ref().or(self.scritta.as_ref())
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

/// Le protezioni che c'erano nella confermata e in `ora`, coi suoi percorsi di `oggi`, non ci sono più.
fn riduzioni(prima: &Confermata, ora: &ConfigDisco, oggi: &Veri) -> Vec<Riduzione> {
    fn forme<'a>(elenco: &'a [String], veri: &Veri) -> Vec<Forma<'a>> {
        elenco.iter().map(|p| Forma::nuova(p, veri)).collect()
    }
    let Confermata { config: vecchia, veri, .. } = prima;
    let escluse = forme(&ora.escluse, oggi);
    let cloud = forme(&ora.cloud, oggi);
    // `suo` è l'elenco dove stava: se il testo c'è ancora, non è stata tolta, ma porta altrove.
    let scoperte = |quali: &[String], suo: &[Forma<'_>], altro: &[Forma<'_>], tolta: fn(String) -> Riduzione, altrove: fn(Girata) -> Riduzione| -> Vec<Riduzione> {
        let coperta = |p: &Forma<'_>| suo.iter().chain(altro).any(|f| f.copre(p));
        let quale = |p: &Forma<'_>| {
            let ancora = suo.iter().filter(|f| f.testo == p.testo || f.scritta.is_some() && f.scritta == p.scritta);
            match ancora.filter_map(|f| oggi.get(f.testo)).next() {
                Some(porta) => altrove(Girata { percorso: p.testo.to_owned(), portava: veri.get(p.testo).cloned(), porta: porta.clone() }),
                None => tolta(p.testo.to_owned()),
            }
        };
        forme(quali, veri).iter().filter(|p| !coperta(p)).map(quale).collect()
    };
    let mut r = scoperte(&vecchia.escluse, &escluse, &[], Riduzione::EsclusaTolta, Riduzione::EsclusaAltrove);
    // Una che adesso è esclusa non si legge nemmeno.
    r.extend(scoperte(&vecchia.cloud, &cloud, &escluse, Riduzione::CloudTolto, Riduzione::CloudAltrove));
    let guardate = forme(&vecchia.guarda, veri);
    r.extend(forme(&ora.guarda, oggi).iter().filter(|g| !guardate.iter().any(|p| g.stessa(p))).map(|g| Riduzione::GuardataAggiunta(g.testo.to_owned())));
    for d in &ora.destinazioni {
        let (nome, percorso) = (d.nome.clone(), d.percorso.clone());
        match vecchia.destinazioni.iter().find(|p| p.id == d.id) {
            None => r.push(Riduzione::DestinazioneNuova { nome, percorso }),
            // Anche il nome: è ciò che la persona legge quando dice di sì.
            Some(p) if p.nome != d.nome || p.volume != d.volume || !Forma::nuova(&d.percorso, oggi).stessa(&Forma::nuova(&p.percorso, veri)) => {
                r.push(Riduzione::DestinazioneCambiata { nome, percorso });
            }
            Some(_) => {}
        }
    }
    if ora.copie < vecchia.copie {
        r.push(Riduzione::MenoCopie { erano: vecchia.copie, sono: ora.copie });
    }
    r
}

/// Salva ciò che la persona ha scelto in isola, e lo dà per confermato. Se la configurazione sul disco è `Ferma` rifiuta e non
/// la tocca: prima si sceglie. Con un errore può essere rimasta sul disco quella nuova, ma mai come confermata.
/// Solo un thread per volta, e su una configurazione appena riletta: chi salva quella che aveva in memoria toglierebbe
/// un'esclusa aggiunta da fuori intanto.
pub fn salva_con(dati: &Path, c: &ConfigDisco, s: &dyn Sistema) -> io::Result<()> {
    match leggi_con(dati, false, s) {
        Lettura::Pronta(_) | Lettura::MaiConfigurato => scrivi_nuova(dati, c, s),
        Lettura::Ferma(..) => Err(io::ErrorKind::InvalidData.into()),
    }
}

/// Come [`salva_con`], qualunque cosa ci sia sul disco: solo dopo che la persona ha scelto di ricominciare. Di una
/// configurazione che non si capisce, o cambiata da fuori, tiene prima una copia, e se era `Ferma` anche dell'ultima
/// confermata, se è diversa: può essere la sola buona. Se una copia non riesce, non sostituisce niente.
pub fn sostituisci(dati: &Path, c: &ConfigDisco, s: &dyn Sistema) -> io::Result<()> {
    if matches!(leggi_con(dati, true, s), Lettura::Ferma(..)) && confermata(dati).is_none_or(|prima| prima.config != *c) {
        if let Some(byte) = leggi_riprovando(|| fs::read(dati.join(CONFERMATA)))? {
            tieni_copia(dati, DI_PRIMA, &byte)?;
        }
    }
    tieni_la_cambiata(dati, c, s)?;
    scrivi_nuova(dati, c, s)
}

/// Prima di sostituire con `nuova` un `disco.json` che si legge ma che nessuno ha confermato, ne tiene una copia: può averlo
/// scritto la persona. Se dice già lo stesso non si perde niente.
fn tieni_la_cambiata(dati: &Path, nuova: &ConfigDisco, s: &dyn Sistema) -> io::Result<()> {
    if let Some(byte) = leggi_riprovando(|| fs::read(dati.join(FILE)))? {
        if let (Lettura::Ferma(..), Some(adesso)) = confronta(dati, &byte, s) {
            if adesso.config != *nuova {
                tieni_copia(dati, CAMBIATO, &byte)?;
            }
        }
    }
    Ok(())
}

/// Dopo un salvataggio non riuscito: se `disco.json` è già `c`, scritto da qui, e la confermata no, che cosa vale adesso. Da lì
/// si può riprovare.
pub fn a_meta(dati: &Path, c: &ConfigDisco, s: &dyn Sistema) -> Option<Lettura> {
    let byte = leggi_riprovando(|| fs::read(dati.join(FILE))).ok()??;
    (byte == serde_json::to_vec_pretty(c).ok()?).then(|| confronta(dati, &byte, s).0)
}

fn scrivi_nuova(dati: &Path, c: &ConfigDisco, s: &dyn Sistema) -> io::Result<()> {
    let mut config = c.clone();
    let oggi = veri_di(&mut config, s.luoghi());
    let veri = ricorda(&mut config, &oggi, confermata(dati).as_ref());
    scrivi_tutte_e_due(dati, Confermata { versione: VERSIONE, config, veri }, &tieni_copia)
}

/// Mette da parte dei byte nella cartella dei dati, col nome dato e un numero.
type Copia<'a> = &'a dyn Fn(&Path, &str, &[u8]) -> io::Result<()>;

/// `copia` mette da parte ciò che non si capisce.
fn scrivi_tutte_e_due(dati: &Path, nuova: Confermata, copia: Copia<'_>) -> io::Result<()> {
    if !nuova.config.coerente() {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let json = serde_json::to_vec_pretty(&nuova.config).map_err(|_| io::ErrorKind::InvalidInput)?;
    if let Some(byte) = leggi_riprovando(|| fs::read(dati.join(FILE)))? {
        if !capisci(&byte).is_ok_and(|c: ConfigDisco| c.coerente()) {
            copia(dati, ROTTO, &byte)?;
        }
    }
    scrivi_atomico(&dati.join(FILE), &json)?;
    scrivi_confermata(dati, &nuova)
}

/// Quante copie diverse di uno stesso file si tengono.
const COPIE_MASSIME: u32 = 100;

/// Mette da parte dei byte in `<nome>-<n>`, mai sopra un altro file; se una copia uguale c'è già, basta quella. La scrittura è
/// atomica: interrotta, non lascia un pezzo che sembra una copia. Al più [`COPIE_MASSIME`] nomi; se uno non si legge, errore subito.
pub(super) fn tieni_copia(dati: &Path, nome: &str, byte: &[u8]) -> io::Result<()> {
    for n in 1..=COPIE_MASSIME {
        let copia = dati.join(format!("{nome}-{n}"));
        match fs::read(&copia) {
            Ok(gia) if gia == byte => return Ok(()),
            Err(e) if e.kind() == io::ErrorKind::NotFound => return scrivi_atomico(&copia, byte),
            Err(e) => return Err(e),
            // Un'altra: non si tocca.
            Ok(_) => {}
        }
    }
    Err(io::ErrorKind::AlreadyExists.into())
}

fn scrivi_confermata(dati: &Path, c: &Confermata) -> io::Result<()> {
    let json = serde_json::to_vec_pretty(c).map_err(|_| io::ErrorKind::InvalidInput)?;
    scrivi_atomico(&dati.join(CONFERMATA), &json)
}

/// Porta la confermata al passo di una configurazione `Pronta` con qualche protezione in più, cambiata da fuori o rimasta a
/// metà di un salvataggio: se no, toglierla di nuovo da fuori non si vedrebbe. Scrive proprio ciò che si è confrontato, senza
/// rileggere `disco.json`. Va chiamata subito dopo ogni [`leggi_con`], prima di ogni altra scrittura.
pub fn allinea_confermata(dati: &Path, l: &Letta) -> io::Result<()> {
    if l.allineata {
        return Ok(());
    }
    scrivi_confermata(dati, &Confermata { versione: VERSIONE, config: l.config.clone(), veri: l.veri.clone() })
}

/// Com'è andata [`conferma`].
#[derive(Debug, Clone, PartialEq)]
#[allow(clippy::large_enum_variant)] // una per volta, letta e subito aperta
pub enum Conferma {
    Fatta(ConfigDisco),
    /// Intanto è cambiato qualcosa, o non c'è niente da confermare: non si è scritto niente, e questa è la lettura nuova.
    Cambiata(Lettura),
}

/// La persona conferma ciò che ha visto, quando la lettura era `Ferma` per [`MotivoFermo::Ridotta`] o
/// [`MotivoFermo::NonConfermata`]. Vale solo se `disco.json` è identico e i suoi percorsi portano dove portavano. Scrive solo
/// la confermata.
pub fn conferma(dati: &Path, visto: &Visto, s: &dyn Sistema) -> io::Result<Conferma> {
    if let Some(byte) = leggi_riprovando(|| fs::read(dati.join(FILE)))? {
        if let (Lettura::Ferma(_, adesso), Some(nuova)) = confronta(dati, &byte, s) {
            if adesso == *visto {
                scrivi_confermata(dati, &nuova)?;
                return Ok(Conferma::Fatta(nuova.config));
            }
        }
    }
    Ok(Conferma::Cambiata(leggi_con(dati, true, s)))
}

/// La persona rivuole l'ultima configurazione confermata, qualunque cosa ci sia adesso in `disco.json`. Un percorso che
/// allora portava altrove si riscrive col posto che aveva: si riprende la cartella, non la strada.
pub fn torna_indietro(dati: &Path, s: &dyn Sistema) -> io::Result<ConfigDisco> {
    let prima = da_rimettere(dati, s).ok_or(io::ErrorKind::InvalidData)?;
    let config = prima.config.clone();
    tieni_la_cambiata(dati, &config, s)?;
    scrivi_tutte_e_due(dati, prima, &tieni_copia)?;
    Ok(config)
}

/// Quella che [`torna_indietro`] rimetterebbe, senza scrivere niente: per farla vedere prima. `None` se non c'è.
pub fn di_prima(dati: &Path, s: &dyn Sistema) -> Option<ConfigDisco> {
    da_rimettere(dati, s).map(|c| c.config)
}

fn da_rimettere(dati: &Path, s: &dyn Sistema) -> Option<Confermata> {
    let Confermata { mut config, veri, .. } = confermata(dati)?;
    let oggi = veri_di(&mut config, s.luoghi());
    let girati: Vec<String> =
        config.percorsi().filter(|p| oggi.contains_key(*p) && !Forma::nuova(p, &oggi).stessa(&Forma::nuova(p, &veri))).map(|p| p.clone()).collect();
    let mut nuovi = veri.clone();
    for p in config.percorsi().filter(|p| girati.contains(p)) {
        if let Some(vero) = veri.get(p) {
            nuovi.insert(vero.clone(), vero.clone());
            p.clone_from(vero);
        }
    }
    let restano: Vec<String> = config.percorsi().map(|p| p.clone()).collect();
    nuovi.retain(|p, _| restano.contains(p));
    Some(Confermata { versione: VERSIONE, config, veri: nuovi })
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

/// Una cartella scelta dalla persona, per dove porta davvero, se sta su un disco di questo PC; se no la frase. `da_leggere`: conta
/// anche il file system, perché ci si legge o ci si scrive.
fn di_questo_pc(p: &str, da_leggere: bool, s: &dyn Sistema) -> Result<(std::path::PathBuf, Componenti), String> {
    let l = s.luoghi();
    let scelta = Path::new(p);
    let in_rete = || format!("{SOLO_QUESTO_PC} Questa è in rete.");
    let altro_disco = || format!("{SOLO_QUESTO_PC} Questa è su un disco rimovibile o di un altro tipo.");
    // Anche `\\?\` comincia così, ma è un percorso di questo PC: lo rifiutano i nomi, che non lo vogliono.
    let speciale = p.starts_with(r"\\?\") || p.starts_with(r"\\.\");
    if p.starts_with(r"\\") && (!speciale || p.get(4..8).is_some_and(|n| n.eq_ignore_ascii_case(r"UNC\"))) {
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
    let (percorso, sua) = vera(l, scelta).ok_or("Questa cartella non c'è, o non si può aprire.")?;
    if !(l.fissa)(&percorso) || da_leggere && !adatto(&percorso, &l.file_system) {
        return Err(altro_disco());
    }
    Ok((percorso, sua))
}

/// Gli elenchi di cartelle della configurazione.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Elenco {
    Guarda,
    Escluse,
    Cloud,
}

impl ConfigDisco {
    pub fn elenco(&self, quale: Elenco) -> &Vec<String> {
        match quale {
            Elenco::Guarda => &self.guarda,
            Elenco::Escluse => &self.escluse,
            Elenco::Cloud => &self.cloud,
        }
    }

    pub fn elenco_mut(&mut self, quale: Elenco) -> &mut Vec<String> {
        match quale {
            Elenco::Guarda => &mut self.guarda,
            Elenco::Escluse => &mut self.escluse,
            Elenco::Cloud => &mut self.cloud,
        }
    }
}

/// Prova una cartella scelta per uno dei tre elenchi, e dà il testo da salvare; se no la frase per la persona. Le regole sono
/// quelle del motore ([`Perimetro`]). Una da guardare si salva per dove porta davvero; le altre com'è scritta la strada, che così
/// resta protetta anche se un giorno porta altrove. Interroga i dischi: fuori dal thread dell'interfaccia.
pub fn valida_cartella(p: &str, dove: Elenco, c: &ConfigDisco, s: &dyn Sistema) -> Result<String, String> {
    let l = s.luoghi();
    let guarda = dove == Elenco::Guarda;
    let (percorso, sua) = di_questo_pc(p, guarda, s)?;
    if guarda && percorso.parent().is_none() {
        return Err("Un disco intero non si può guardare: scegli una cartella.".into());
    }
    let testo = if guarda { percorso.to_str().ok_or("Questa cartella non si può usare.")? } else { p }.to_owned();
    let gia = |g: &String| vera(l, Path::new(g)).map(|(_, c)| c).or_else(|| componenti(Path::new(g))).is_some_and(|c| c == sua);
    if c.elenco(dove).iter().any(gia) {
        return Err("Questa cartella c'è già.".into());
    }
    let di_sistema = l.sistema.as_deref().map_err(|_| "Non si riesce a sapere quali cartelle sono di Windows. Riprova più tardi.")?;
    let sola = vec![testo.clone()];
    let r = match dove {
        Elenco::Guarda => richiesta(sola),
        Elenco::Escluse => Richiesta { escluse: sola, ..richiesta(Vec::new()) },
        Elenco::Cloud => Richiesta { cloud: sola, ..richiesta(Vec::new()) },
    };
    // Senza cartelle da guardare la richiesta non passa mai: conta se il rifiuto parla di questa.
    match Perimetro::nuovo(&r, di_sistema, l.fissa, l.risolvi, &*l.esiste, l.file_system) {
        Err(e) if guarda && e.quale == Some(Quale::Radice(0)) => {
            Err("Questa cartella non si può guardare: è di Windows, dei programmi o dei dati delle app, o sta dentro un progetto Git.".into())
        }
        Err(e) if guarda || e.quale.is_some() => Err("Questa cartella non si può usare.".into()),
        _ => Ok(testo),
    }
}

/// Perché una cartella da guardare non si legge.
#[derive(Clone, PartialEq, Eq)]
pub enum NonSiLegge {
    NonSiTrova,
    /// Sta dentro questa esclusa, com'è scritta.
    Dentro(String),
    NonSiPuo,
}

impl fmt::Debug for NonSiLegge {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::NonSiTrova => "NonSiTrova",
            Self::Dentro(_) => "Dentro",
            Self::NonSiPuo => "NonSiPuo",
        })
    }
}

/// Per ogni cartella da guardare, perché non si legge, con le regole del motore. Interroga i dischi.
pub fn non_si_leggono(c: &ConfigDisco, letta: Option<&Letta>, s: &dyn Sistema) -> Vec<Option<NonSiLegge>> {
    let l = s.luoghi();
    let di_sistema = l.sistema.as_deref().unwrap_or_default();
    let prova = |g: &str, sistema: &[std::path::PathBuf], escluse: Vec<String>| {
        let r = Richiesta { escluse, ..richiesta(vec![g.to_owned()]) };
        Perimetro::nuovo(&r, sistema, l.fissa, l.risolvi, &*l.esiste, l.file_system).err()
    };
    let escluse = protezioni(c, letta).escluse;
    // Di ognuna, tutti i posti che protegge; una che non si trova farebbe rifiutare tutto, e non contiene niente.
    let posti: Vec<(&String, Vec<String>)> = c
        .escluse
        .iter()
        .enumerate()
        .map(|(i, e)| (e, escluse.percorsi.iter().enumerate().filter(|(j, p)| escluse.voce(*j) == Some(i) && vera(l, Path::new(p)).is_some()).map(|(_, p)| p.clone()).collect()))
        .collect();
    let perche = |g: &String| {
        if vera(l, Path::new(g)).is_none() {
            return Some(NonSiLegge::NonSiTrova);
        }
        if prova(g, di_sistema, Vec::new()).is_some() {
            return Some(NonSiLegge::NonSiPuo);
        }
        posti.iter().find(|(_, p)| !p.is_empty() && prova(g, &[], p.clone()).is_some()).map(|(e, _)| NonSiLegge::Dentro((*e).clone()))
    };
    c.guarda.iter().map(perche).collect()
}

/// Se una cartella delle impostazioni si trova. Non cerca quelle in rete.
pub fn si_trova(p: &str, s: &dyn Sistema) -> bool {
    vera(s.luoghi(), Path::new(p)).is_some()
}

/// Prova una cartella scelta come destinazione, e la dà pronta da salvare; se no la frase per la persona. Le regole sono
/// quelle con cui si spostano i file (`disco_azioni::luogo`); prima si guarda ciò che ha una frase sua.
///
/// `letta` è la configurazione sul disco: anche i posti dove le sue protezioni portavano restano vietati (vedi [`protezioni`]).
///
/// Crea un file di prova, aspetta il disco e può fermarsi per qualche secondo: va chiamata fuori dal thread dell'interfaccia.
pub fn valida_destinazione(p: &str, c: &ConfigDisco, letta: Option<&Letta>, s: &dyn Sistema) -> Result<Destinazione, String> {
    let l = s.luoghi();
    let (percorso, vera_sua) = di_questo_pc(p, true, s)?;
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
    let Protezioni { escluse, cloud } = protezioni(c, letta);
    if let Some(manca) = escluse.percorsi.iter().chain(&cloud.percorsi).find(|e| vera(l, Path::new(e)).is_none()) {
        return Err(format!("Prima va sistemata «{manca}», fra le escluse o nel cloud: non si trova."));
    }
    guarda_dove(&escluse.percorsi, &cloud.percorsi).map_err(|m| if m == Motivo::NelCloud { nel_cloud } else { "Questa cartella è dentro una che hai escluso." })?;
    // Ciò che è già a posto non deve tornare fra le cose da riordinare.
    for g in &c.guarda {
        let sua = vera(l, Path::new(g)).map(|(_, c)| c).or_else(|| componenti(Path::new(g)));
        if sua.is_some_and(|sua| sua.starts_with(&vera_sua)) {
            return Err(format!("Questa cartella contiene «{g}», che è fra quelle da guardare: scegline una più interna."));
        }
    }
    let volume = s.volume(&percorso).ok_or("Non si riesce a riconoscere il disco di questa cartella.")?;
    prova_di_scrittura(&percorso, &*l.esiste)?;
    let nome = percorso.file_name().and_then(|n| n.to_str()).unwrap_or(&testo).to_owned();
    Ok(Destinazione { id: a_caso().ok_or("Qualcosa non ha funzionato: riprova.")?, nome, percorso: testo, volume, extra: Extra::new() })
}

/// Sedici cifre a caso.
pub fn a_caso() -> Option<String> {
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
    let mut aperto = apri_di_prova(&file).map_err(|_| non_si_scrive())?;
    let scritto = aperto.write_all(b"isola").and_then(|()| aperto.sync_all());
    drop(aperto);
    if !sparito(&file, esiste) {
        return Err(format!("In questa cartella isola non riesce a togliere i file. C'è rimasto quello di prova, «{nome}» in «{}»: puoi eliminarlo tu.", cartella.display()));
    }
    scritto.map_err(|_| non_si_scrive())
}

/// Un file nuovo, che Windows toglie quando si chiude.
fn apri_di_prova(file: &Path) -> io::Result<File> {
    File::options()
        .write(true)
        .create_new(true)
        .access_mode(GENERIC_WRITE.0 | win::DELETE.0)
        .share_mode((win::FILE_SHARE_READ | win::FILE_SHARE_DELETE).0)
        .custom_flags(win::FILE_FLAG_DELETE_ON_CLOSE.0)
        .open(file)
}

/// Aspetta al più un secondo che non ci sia più: un antivirus può tenerlo aperto per un attimo.
fn sparito(file: &Path, esiste: &dyn Fn(&Path) -> io::Result<bool>) -> bool {
    let fino = Instant::now() + Duration::from_secs(1);
    while !matches!(esiste(file), Ok(false)) {
        if Instant::now() >= fino {
            return false;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    true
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

    #[track_caller]
    fn pronta(b: &Banco) -> ConfigDisco {
        letta(b).config
    }

    #[track_caller]
    fn letta(b: &Banco) -> Letta {
        let Lettura::Pronta(l) = leggi_qui(b) else { panic!("{:?}", leggi_qui(b)) };
        l
    }

    #[track_caller]
    fn ferma(b: &Banco) -> (MotivoFermo, Visto) {
        let Lettura::Ferma(m, v) = leggi_qui(b) else { panic!("non è ferma") };
        (m, v)
    }

    #[track_caller]
    fn ridotta_ora(b: &Banco) -> Vec<Riduzione> {
        let (MotivoFermo::Ridotta(r), _) = ferma(b) else { panic!("{:?}", ferma(b)) };
        r
    }

    /// Una giunzione che c'era ora porta altrove.
    fn gira(b: &Banco, strada: &str, dove: &str) {
        fs::remove_dir(b.percorso(strada)).unwrap();
        giunzione(&b.percorso(strada), &b.cartella(dove));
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
        salva_con(&b.dati(), &c, &b).unwrap();
        cambia(&b, &mut c);
        da_fuori(&b, &c);
        let prima = fs::read(b.dati().join(FILE)).unwrap();
        let r = match leggi_qui(&b) {
            Lettura::Pronta(letta) => {
                assert_eq!(letta.config, c);
                vec![]
            }
            Lettura::Ferma(MotivoFermo::Ridotta(r), _) => r,
            altro => panic!("{altro:?}"),
        };
        assert_eq!(fs::read(b.dati().join(FILE)).unwrap(), prima);
        r
    }

    /// Le cartelle da guardare passano per le regole del motore; le protette si salvano com'è scritta la strada.
    #[test]
    fn cartelle_da_aggiungere() {
        let b = Banco::nuovo();
        let c = completa(&b);
        for nome in ["nuova", "sistema-finto/dentro", "progetto/.git", "progetto/dentro"] {
            b.cartella(nome);
        }
        giunzione(&b.percorso("collegata"), &b.cartella("vera"));
        let di = |p: &str, dove| valida_cartella(p, dove, &c, &b);
        for dove in [Elenco::Guarda, Elenco::Escluse, Elenco::Cloud] {
            assert_eq!(di(&b.percorso("nuova"), dove), Ok(b.percorso("nuova")));
            assert_eq!(di(&c.elenco(dove)[0], dove), Err("Questa cartella c'è già.".into()), "{dove:?}");
            assert_eq!(di(&c.elenco(dove)[0].to_uppercase(), dove), Err("Questa cartella c'è già.".into()), "{dove:?}");
            for sbagliata in ["", "relativa", r"\\?\C:\a", &b.percorso("mai-vista"), r"R:\Foto"] {
                assert!(di(sbagliata, dove).is_err(), "{dove:?} {sbagliata}");
            }
        }
        assert_eq!(di(&b.percorso("collegata"), Elenco::Guarda), Ok(b.percorso("vera")));
        assert_eq!(di(&b.percorso("collegata"), Elenco::Escluse), Ok(b.percorso("collegata")));
        for no in ["sistema-finto/dentro", "progetto/dentro"] {
            assert!(di(&b.percorso(no), Elenco::Guarda).unwrap_err().contains("è di Windows"), "{no}");
        }
        let radice = b.base.ancestors().last().unwrap().to_str().unwrap();
        assert!(di(radice, Elenco::Guarda).unwrap_err().contains("Un disco intero"));
    }

    #[test]
    fn perche_non_si_leggono() {
        let b = Banco::nuovo();
        let mut c = completa(&b);
        c.guarda = vec![b.cartella("scaricati"), b.cartella("privata/foto"), b.cartella("privata"), b.percorso("sparita"), b.cartella("sistema-finto/x")];
        // Un'esclusa che non si trova non deve far sembrare sbagliate le altre.
        c.escluse.push(b.percorso("mai-vista"));
        let dentro = || Some(NonSiLegge::Dentro(b.percorso("privata")));
        assert!(non_si_leggono(&c, None, &b) == [None, dentro(), dentro(), Some(NonSiLegge::NonSiTrova), Some(NonSiLegge::NonSiPuo)]);
        assert!(!format!("{:?}", non_si_leggono(&c, None, &b)).contains("privata"));
        assert!(si_trova(&b.percorso("privata"), &b) && !si_trova(&b.percorso("sparita"), &b));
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
        assert_eq!(ferma(&b).0, MotivoFermo::Manca);
        assert!(nomi(&b.dati()).is_empty());
        // Anche se `assistente.json` se n'è dimenticato: la confermata dice che c'era.
        salva_con(&b.dati(), &completa(&b), &b).unwrap();
        fs::remove_file(b.dati().join(FILE)).unwrap();
        assert!(matches!(leggi_con(&b.dati(), false, &b), Lettura::Ferma(MotivoFermo::Manca, _)));
        assert_eq!(nomi(&b.dati()), [CONFERMATA]);
    }

    /// Se `assistente.json` riparte di serie, la guida non deve coprire le escluse che ci sono.
    #[test]
    fn i_file_valgono_piu_del_segno() {
        let b = Banco::nuovo();
        let c = completa(&b);
        salva_con(&b.dati(), &c, &b).unwrap();
        assert!(matches!(leggi_con(&b.dati(), false, &b), Lettura::Pronta(l) if l.config == c));
        fs::write(b.dati().join(FILE), "{").unwrap();
        assert!(matches!(leggi_con(&b.dati(), false, &b), Lettura::Ferma(MotivoFermo::Illeggibile, _)));
    }

    #[test]
    fn salvata_e_riletta() {
        let b = Banco::nuovo();
        let mut c = completa(&b);
        c.categorie[0].sotto = r"Carte\Da leggere".into();
        salva_con(&b.dati(), &c, &b).unwrap();
        assert_eq!(pronta(&b), c.clone());
        // Con ciò che qualche editor mette in testa.
        fs::write(b.dati().join(FILE), format!("\u{feff}{}", serde_json::to_string(&c).unwrap())).unwrap();
        assert_eq!(pronta(&b), c);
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
            salva_con(&b.dati(), &c, &b).unwrap();
            fs::write(b.dati().join(FILE), &caso).unwrap();
            assert_eq!(ferma(&b).0, MotivoFermo::Illeggibile, "{caso}");
            assert!(salva_con(&b.dati(), &c, &b).is_err());
            assert_eq!(fs::read_to_string(b.dati().join(FILE)).unwrap(), caso);
            assert!(!nomi(&b.dati()).iter().any(|n| n.ends_with(".tmp")));
            sostituisci(&b.dati(), &c, &b).unwrap();
        }
        assert_eq!(pronta(&b), c);
    }

    #[test]
    fn versione_futura() {
        let b = Banco::nuovo();
        let c = completa(&b);
        salva_con(&b.dati(), &c, &b).unwrap();
        // Il resto può avere una forma che non conosciamo.
        let nuova = r#"{"versione":2,"escluse":{"altra":"forma"}}"#;
        fs::write(b.dati().join(FILE), nuova).unwrap();
        assert_eq!(ferma(&b).0, MotivoFermo::VersioneNuova);
        assert!(salva_con(&b.dati(), &c, &b).is_err());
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
        salva_con(&b.dati(), &c, &b).unwrap();
        da_fuori(&b, &ConfigDisco { copie: 0, ..c });
        assert_eq!(ferma(&b).0, MotivoFermo::Ridotta(vec![Riduzione::MenoCopie { erano: 2, sono: 1 }]));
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

    /// Il giro è uno solo: le frequenze di prima non danno errore, e restano dove sono.
    #[test]
    fn frequenze_di_prima_conservate() {
        let b = Banco::nuovo();
        let mut v = serde_json::to_value(completa(&b)).unwrap();
        assert!(v["quando"].get("leggeroGiorni").is_none());
        v["quando"]["leggeroGiorni"] = 1.into();
        v["quando"]["profondoGiorni"] = "sette".into();
        let c: ConfigDisco = serde_json::from_value(v.clone()).unwrap();
        assert_eq!(serde_json::to_value(&c).unwrap(), v);
    }

    #[test]
    fn soglie_nei_limiti() {
        let b = Banco::nuovo();
        let c = completa(&b);
        salva_con(&b.dati(), &c, &b).unwrap();
        let mut v = serde_json::to_value(&c).unwrap();
        for (scritto, kb, percento) in [(serde_json::json!(0), 1, 1), (serde_json::json!(-5), 1, 1), (serde_json::json!(1e30), 1024 * 1024, 50), (serde_json::json!(20), 20, 20)] {
            v["soglie"] = serde_json::json!({ "doppioniKb": scritto, "spazioPercento": scritto });
            fs::write(b.dati().join(FILE), v.to_string()).unwrap();
            let letta = pronta(&b);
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
        fs::write(b.dati().join(FILE), v.to_string()).unwrap();
        let (_, visto) = ferma(&b);
        assert!(matches!(conferma(&b.dati(), &visto, &b), Ok(Conferma::Fatta(_))));
        salva_con(&b.dati(), &pronta(&b), &b).unwrap();
        let sul_disco = |f| serde_json::from_slice::<serde_json::Value>(&fs::read(b.dati().join(f)).unwrap()).unwrap();
        assert_eq!((sul_disco(FILE), &sul_disco(CONFERMATA)["config"]), (v.clone(), &v));
    }

    #[test]
    fn scrittura_atomica() {
        let b = Banco::nuovo();
        let c = completa(&b);
        salva_con(&b.dati(), &c, &b).unwrap();
        assert_eq!(nomi(&b.dati()), [CONFERMATA, FILE], "nessun temporaneo");
        let adesso = || [FILE, CONFERMATA].map(|f| fs::read(b.dati().join(f)).unwrap());
        let prima = adesso();
        // Il temporaneo non si può creare: resta tutto com'era.
        let tmp = b.dati().join(format!("{FILE}.tmp"));
        fs::create_dir(&tmp).unwrap();
        assert!(salva_con(&b.dati(), &ConfigDisco { copie: 3, ..c.clone() }, &b).is_err());
        assert_eq!(adesso(), prima);
        fs::remove_dir(&tmp).unwrap();
        // Una che poi non si leggerebbe non si salva.
        assert!(salva_con(&b.dati(), &ConfigDisco { versione: 2, ..c }, &b).is_err());
        assert_eq!(adesso(), prima);
    }

    /// Isola si ferma dopo la prima delle due scritture: una protezione tolta non passa per confermata.
    #[test]
    fn arresto_fra_le_due_scritture() {
        let b = Banco::nuovo();
        let c = completa(&b);
        salva_con(&b.dati(), &c, &b).unwrap();
        fs::create_dir(b.dati().join(format!("{CONFERMATA}.tmp"))).unwrap();
        let meno = ConfigDisco { escluse: vec![], ..c.clone() };
        assert!(salva_con(&b.dati(), &meno, &b).is_err());
        assert_eq!(ridotta_ora(&b).len(), 2);
        // Finché è ferma si sceglie: salvare la confermerebbe senza dirlo.
        fs::remove_dir(b.dati().join(format!("{CONFERMATA}.tmp"))).unwrap();
        assert!(salva_con(&b.dati(), &c, &b).is_err());
        // Al primo salvataggio la confermata non c'è ancora.
        fs::remove_file(b.dati().join(CONFERMATA)).unwrap();
        assert_eq!(ferma(&b).0, MotivoFermo::NonConfermata(Box::new(meno)));
    }

    #[test]
    fn confermata_che_non_si_legge() {
        let b = Banco::nuovo();
        let c = completa(&b);
        salva_con(&b.dati(), &c, &b).unwrap();
        for rotta in ["", "{", r#"{"versione":2}"#] {
            fs::write(b.dati().join(CONFERMATA), rotta).unwrap();
            assert_eq!(ferma(&b).0, MotivoFermo::NonConfermata(Box::new(c.clone())), "{rotta}");
            assert!(torna_indietro(&b.dati(), &b).is_err());
        }
    }

    #[test]
    fn confermare_o_tornare_indietro() {
        let b = Banco::nuovo();
        let c = completa(&b);
        salva_con(&b.dati(), &c, &b).unwrap();
        let meno = ConfigDisco { escluse: vec![], ..c.clone() };
        da_fuori(&b, &meno);
        let (_, visto) = ferma(&b);
        // Mentre la persona leggeva è cambiata ancora: ciò che ha visto non vale più, e si dà la lettura nuova.
        da_fuori(&b, &ConfigDisco { copie: 1, ..meno.clone() });
        assert_eq!(conferma(&b.dati(), &visto, &b).unwrap(), Conferma::Cambiata(leggi_qui(&b)));
        assert_eq!(ridotta_ora(&b).len(), 3);
        da_fuori(&b, &meno);
        assert_eq!(conferma(&b.dati(), &visto, &b).unwrap(), Conferma::Fatta(meno.clone()));
        assert_eq!(pronta(&b), meno);
        for rovina in ["{", r#"{"versione":2}"#] {
            fs::write(b.dati().join(FILE), rovina).unwrap();
            let (_, visto) = ferma(&b);
            assert!(matches!(conferma(&b.dati(), &visto, &b), Ok(Conferma::Cambiata(Lettura::Ferma(..)))), "non c'è niente da confermare");
            assert_eq!(torna_indietro(&b.dati(), &b).unwrap(), meno);
            assert_eq!(pronta(&b), meno);
        }
        fs::remove_file(b.dati().join(CONFERMATA)).unwrap();
        let (_, visto) = ferma(&b);
        conferma(&b.dati(), &visto, &b).unwrap();
        assert_eq!(pronta(&b), meno);
    }

    /// Si conferma solo ciò che si è visto, anche quando il motivo resta uguale.
    #[test]
    fn conferma_solo_cio_che_si_e_visto() {
        // La confermata manca; mentre si aspetta, un altro toglie un'esclusa.
        let b = Banco::nuovo();
        let c = completa(&b);
        da_fuori(&b, &c);
        let (_, visto) = ferma(&b);
        da_fuori(&b, &ConfigDisco { escluse: vec![], ..c.clone() });
        assert_eq!(conferma(&b.dati(), &visto, &b).unwrap(), Conferma::Cambiata(leggi_qui(&b)));
        assert!(!b.dati().join(CONFERMATA).exists());
        // Una destinazione già segnata cambia ancora: l'elenco delle riduzioni è identico.
        let b = Banco::nuovo();
        let mut c = completa(&b);
        salva_con(&b.dati(), &c, &b).unwrap();
        c.destinazioni[0].volume = "primo".into();
        da_fuori(&b, &c);
        let (motivo, visto) = ferma(&b);
        c.destinazioni[0].volume = "secondo".into();
        da_fuori(&b, &c);
        assert_eq!(ferma(&b).0, motivo);
        assert!(matches!(conferma(&b.dati(), &visto, &b), Ok(Conferma::Cambiata(_))));
        assert_eq!(ferma(&b).0, motivo);
        // Il file è lo stesso, ma un'esclusa ora porta altrove.
        let b = Banco::nuovo();
        giunzione(&b.percorso("strada"), &b.cartella("privata"));
        let c = ConfigDisco { escluse: vec![b.percorso("strada")], ..completa(&b) };
        da_fuori(&b, &c);
        let (_, visto) = ferma(&b);
        gira(&b, "strada", "altra");
        assert!(matches!(conferma(&b.dati(), &visto, &b), Ok(Conferma::Cambiata(_))));
    }

    /// Una giunzione confermata che poi porta altrove è una riduzione, anche se il testo è lo stesso.
    #[test]
    fn giunzione_girata_altrove() {
        type Metti = fn(&mut ConfigDisco, String);
        type Atteso = fn(&Riduzione) -> bool;
        fn girata(g: &Girata) -> bool {
            g.percorso.ends_with(r"\strada") && g.portava.as_ref().is_some_and(|p| p.ends_with(r"\vera")) && g.porta.ends_with(r"\altra")
        }
        let casi: [(Metti, Atteso); 4] = [
            (|c, p| c.escluse.push(p), |r| matches!(r, Riduzione::EsclusaAltrove(g) if girata(g))),
            (|c, p| c.cloud.push(p), |r| matches!(r, Riduzione::CloudAltrove(g) if girata(g))),
            (|c, p| c.guarda.push(p), |r| matches!(r, Riduzione::GuardataAggiunta(_))),
            (|c, p| c.destinazioni[0].percorso = p, |r| matches!(r, Riduzione::DestinazioneCambiata { .. })),
        ];
        for (n, (metti, atteso)) in casi.into_iter().enumerate() {
            let b = Banco::nuovo();
            giunzione(&b.percorso("strada"), &b.cartella("vera"));
            let mut c = completa(&b);
            metti(&mut c, b.percorso("strada"));
            salva_con(&b.dati(), &c, &b).unwrap();
            assert_eq!(pronta(&b), c);
            // Sparita per un po': non ferma, e un salvataggio intanto non fa dimenticare dove portava.
            fs::remove_dir(b.percorso("strada")).unwrap();
            assert_eq!(pronta(&b), c, "{n}");
            salva_con(&b.dati(), &c, &b).unwrap();
            allinea_confermata(&b.dati(), &letta(&b)).unwrap();
            giunzione(&b.percorso("strada"), &b.cartella("altra"));
            let r = ridotta_ora(&b);
            assert!(r.len() == 1 && atteso(&r[0]), "{n}: {r:?}");
            // Tornando indietro si riprende il posto, non il testo.
            let tornata = torna_indietro(&b.dati(), &b).unwrap();
            assert_eq!(pronta(&b), tornata);
            let testo = serde_json::to_string(&tornata).unwrap();
            assert!(testo.contains("vera") && !testo.contains("strada"), "{n}");
        }
    }

    /// Un'esclusa aggiunta da fuori, dopo [`allinea_confermata`], non si può più togliere senza che si veda.
    #[test]
    fn allineare_la_confermata() {
        let b = Banco::nuovo();
        giunzione(&b.percorso("strada"), &b.cartella("vera"));
        let c = completa(&b);
        salva_con(&b.dati(), &c, &b).unwrap();
        // Se dicono già le stesse cose non si scrive.
        let tmp = b.dati().join(format!("{CONFERMATA}.tmp"));
        fs::create_dir(&tmp).unwrap();
        allinea_confermata(&b.dati(), &letta(&b)).unwrap();
        let mut piu = c.clone();
        piu.escluse.push(b.percorso("strada"));
        da_fuori(&b, &piu);
        let l = letta(&b);
        assert!(allinea_confermata(&b.dati(), &l).is_err(), "qui si scrive");
        fs::remove_dir(&tmp).unwrap();
        // Vale ciò che si è confrontato: ciò che è successo dopo si deve vedere.
        da_fuori(&b, &c);
        gira(&b, "strada", "altra");
        allinea_confermata(&b.dati(), &l).unwrap();
        assert!(matches!(ridotta_ora(&b)[..], [Riduzione::EsclusaTolta(_)]));
        da_fuori(&b, &piu);
        assert!(matches!(ridotta_ora(&b)[..], [Riduzione::EsclusaAltrove(_)]), "ora porta altrove");
    }

    /// Una che alla conferma non si trovava, e ora porta altrove da com'è scritta: c'è ancora, ma non è quella.
    #[test]
    fn altrove_senza_sapere_dove_portava() {
        let b = Banco::nuovo();
        let c = ConfigDisco { escluse: vec![b.percorso("strada")], ..completa(&b) };
        salva_con(&b.dati(), &c, &b).unwrap();
        giunzione(&b.percorso("strada"), &b.cartella("altra"));
        let girata = Girata { percorso: b.percorso("strada"), portava: None, porta: b.percorso("altra") };
        assert_eq!(ridotta_ora(&b), [Riduzione::EsclusaAltrove(girata)]);
    }

    /// Una protezione vale dove porta oggi e dove portava quando è stata confermata.
    #[test]
    fn protezioni_di_oggi_e_di_quando_si_e_confermato() {
        let b = Banco::nuovo();
        giunzione(&b.percorso("strada"), &b.cartella("vera"));
        giunzione(&b.percorso("via"), &b.cartella("nuvola vera"));
        let mut c = completa(&b);
        c.escluse = vec![b.percorso("strada"), b.cartella("privata").to_uppercase()];
        c.cloud = vec![b.cartella("nuvola"), b.percorso("via")];
        salva_con(&b.dati(), &c, &b).unwrap();
        let attese = |p: &Protezioni| {
            // Prima i testi, com'erano e in quell'ordine; la seconda è lo stesso posto scritto diverso, e non si ripete.
            assert_eq!(p.escluse.percorsi, [b.percorso("strada"), b.percorso("privata").to_uppercase(), b.percorso("vera")]);
            assert_eq!(p.cloud.percorsi, [b.percorso("nuvola"), b.percorso("via"), b.percorso("nuvola vera")]);
            assert_eq!([0, 1, 2, 3].map(|i| p.escluse.voce(i)), [Some(0), Some(1), Some(0), None]);
            assert_eq!([0, 1, 2, 3].map(|i| p.cloud.voce(i)), [Some(0), Some(1), Some(1), None]);
        };
        let l = letta(&b);
        attese(&protezioni(&c, Some(&l)));
        // Sparita: il testo resta, e il posto di prima pure.
        fs::remove_dir(b.percorso("strada")).unwrap();
        attese(&protezioni(&c, Some(&letta(&b))));
        // Girata altrove dopo la lettura: il testo vale per il posto nuovo, e quello di prima resta vietato anche come destinazione.
        giunzione(&b.percorso("strada"), &b.cartella("altra"));
        for dove in ["vera", "altra"] {
            assert!(valida_destinazione(&b.percorso(dove), &c, Some(&l), &b).unwrap_err().contains("hai escluso"), "{dove}");
        }
        assert!(valida_destinazione(&b.percorso("nuvola vera"), &c, Some(&l), &b).unwrap_err().contains("cloud"));
        // Mai configurato, o una tolta in pagina e non ancora salvata: solo ciò che c'è scritto.
        assert_eq!(protezioni(&c, None).escluse.percorsi, c.escluse);
        c.escluse.remove(0);
        assert_eq!(protezioni(&c, Some(&l)).escluse.percorsi, c.escluse);
    }

    /// Le cartelle da guardare solo dove portavano al confronto: un posto di prima non si legge.
    #[test]
    fn guardate_solo_dove_portano() {
        let b = Banco::nuovo();
        giunzione(&b.percorso("strada"), &b.cartella("vera"));
        let c = ConfigDisco { guarda: vec![b.percorso("strada"), b.percorso("scaricati")], ..completa(&b) };
        salva_con(&b.dati(), &c, &b).unwrap();
        let (vera, scaricati) = (b.percorso("vera"), b.percorso("scaricati"));
        assert_eq!(letta(&b).guarda(), [Some(vera.as_str()), Some(scaricati.as_str())]);
        fs::remove_dir(b.percorso("strada")).unwrap();
        assert_eq!(letta(&b).guarda(), [None, Some(scaricati.as_str())]);
    }

    /// Una protezione che cresce non ferma.
    #[test]
    fn protezioni_che_crescono() {
        assert_eq!(ridotta(|b, c| c.escluse[0] = b.base.to_str().unwrap().into()), []);
        assert_eq!(ridotta(|b, c| c.cloud[0] = b.base.to_str().unwrap().into()), []);
        assert_eq!(ridotta(|_, c| c.escluse.append(&mut c.cloud)), []);
        // Ma non il contrario, e una cartella che non si trova non copre niente.
        assert_eq!(ridotta(|b, c| c.cloud[0] = b.cartella("nuvola/dentro")).len(), 1);
        assert_eq!(ridotta(|_, c| c.escluse[0] = r"R:\".into()).len(), 1);
    }

    /// Prima di sostituire una configurazione che non si capisce se ne tiene una copia.
    #[test]
    fn copia_di_quella_rovinata() {
        let b = Banco::nuovo();
        let c = completa(&b);
        salva_con(&b.dati(), &c, &b).unwrap();
        fs::write(b.dati().join("disco.json.rotto-1"), "di prima").unwrap();
        for (n, rovina) in [(2, "{"), (3, r#"{"versione":2}"#)] {
            fs::write(b.dati().join(FILE), rovina).unwrap();
            if n == 2 { sostituisci(&b.dati(), &c, &b).unwrap() } else { drop(torna_indietro(&b.dati(), &b).unwrap()) }
            assert_eq!(fs::read_to_string(b.dati().join(format!("disco.json.rotto-{n}"))).unwrap(), rovina);
            assert_eq!(pronta(&b), c);
        }
        // Una buona non si copia.
        sostituisci(&b.dati(), &ConfigDisco { copie: 3, ..c.clone() }, &b).unwrap();
        assert_eq!(fs::read_to_string(b.dati().join("disco.json.rotto-1")).unwrap(), "di prima");
        assert_eq!(nomi(&b.dati()).len(), 5);
        // La copia non riesce: resta tutto com'è.
        fs::write(b.dati().join(FILE), "{").unwrap();
        let nuova = Confermata { versione: VERSIONE, config: c.clone(), veri: Veri::new() };
        assert!(scrivi_tutte_e_due(&b.dati(), nuova, &|_, _, _| Err(io::ErrorKind::StorageFull.into())).is_err());
        assert_eq!((fs::read_to_string(b.dati().join(FILE)).unwrap().as_str(), nomi(&b.dati()).len()), ("{", 5));
        torna_indietro(&b.dati(), &b).unwrap();
        // Se adesso non si può leggere non si può copiare, e resta tutto com'è.
        let prima = fs::read(b.dati().join(CONFERMATA)).unwrap();
        let tenuta = File::options().read(true).share_mode(win::FILE_SHARE_DELETE.0).open(b.dati().join(FILE)).unwrap();
        assert!(sostituisci(&b.dati(), &c, &b).is_err());
        drop(tenuta);
        assert_eq!((pronta(&b).copie, fs::read(b.dati().join(CONFERMATA)).unwrap()), (3, prima));
    }

    /// Riprovando, lo stesso contenuto non si copia due volte; e una copia interrotta non lascia niente.
    #[test]
    fn copia_una_volta_sola() {
        let b = Banco::nuovo();
        let c = completa(&b);
        salva_con(&b.dati(), &c, &b).unwrap();
        fs::write(b.dati().join(FILE), "{").unwrap();
        // La copia riesce, la scrittura no.
        let tmp = b.dati().join(format!("{FILE}.tmp"));
        fs::create_dir(&tmp).unwrap();
        for _ in 0..3 {
            assert!(torna_indietro(&b.dati(), &b).is_err());
        }
        assert_eq!(nomi(&b.dati()), [CONFERMATA, FILE, "disco.json.rotto-1", "disco.json.tmp"]);
        fs::remove_dir(&tmp).unwrap();
        // Un contenuto diverso ha la sua, e se non si riesce a scriverla non resta un pezzo col suo nome.
        fs::write(b.dati().join(FILE), "[").unwrap();
        let tmp = b.dati().join("disco.json.rotto-2.tmp");
        fs::create_dir(&tmp).unwrap();
        assert!(torna_indietro(&b.dati(), &b).is_err());
        assert_eq!(nomi(&b.dati()), [CONFERMATA, FILE, "disco.json.rotto-1", "disco.json.rotto-2.tmp"]);
        assert_eq!(fs::read_to_string(b.dati().join(FILE)).unwrap(), "[");
        fs::remove_dir(&tmp).unwrap();
        torna_indietro(&b.dati(), &b).unwrap();
        assert_eq!(fs::read_to_string(b.dati().join("disco.json.rotto-2")).unwrap(), "[");
        assert_eq!(pronta(&b), c);
    }

    /// Al più cento copie, e un errore che non sia «c'è già» ferma subito.
    #[test]
    fn copie_con_un_limite() {
        let b = Banco::nuovo();
        for n in 1..100 {
            fs::write(b.dati().join(format!("x-{n}")), n.to_string()).unwrap();
        }
        tieni_copia(&b.dati(), "x", b"nuova").unwrap();
        assert_eq!(fs::read(b.dati().join("x-100")).unwrap(), b"nuova");
        assert_eq!(tieni_copia(&b.dati(), "x", b"un'altra").unwrap_err().kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(nomi(&b.dati()).len(), 100);
        // Una già tenuta basta ancora.
        tieni_copia(&b.dati(), "x", b"7").unwrap();
        // Una cartella con quel nome non si legge: non si prova col nome dopo.
        fs::create_dir(b.dati().join("y-1")).unwrap();
        assert!(tieni_copia(&b.dati(), "y", b"a").is_err());
        assert!(!b.dati().join("y-2").exists());
    }

    /// Ricominciando, l'ultima configurazione buona non sparisce.
    #[test]
    fn copia_della_confermata_ricominciando() {
        let b = Banco::nuovo();
        let c = completa(&b);
        let nuova = ConfigDisco { escluse: vec![], ..c.clone() };
        let sul_disco = |nome: &str| fs::read(b.dati().join(nome)).unwrap();
        // Rovinata, sparita, o con meno protezioni.
        let rovine: [&dyn Fn(); 3] = [&|| fs::write(b.dati().join(FILE), "{").unwrap(), &|| fs::remove_file(b.dati().join(FILE)).unwrap(), &|| da_fuori(&b, &nuova)];
        for (n, rovina) in rovine.into_iter().enumerate() {
            let buona = ConfigDisco { copie: n as u8 + 1, ..c.clone() };
            // Un salvataggio normale non ne lascia.
            sostituisci(&b.dati(), &buona, &b).unwrap();
            let quante = nomi(&b.dati()).len();
            salva_con(&b.dati(), &buona, &b).unwrap();
            assert_eq!(nomi(&b.dati()).len(), quante);
            let confermata = sul_disco(CONFERMATA);
            rovina();
            sostituisci(&b.dati(), &nuova, &b).unwrap();
            assert_eq!(sul_disco(&format!("{DI_PRIMA}-{}", n + 1)), confermata);
            assert_eq!(pronta(&b), nuova);
        }
        // Se non si può copiare, non si sostituisce.
        fs::write(b.dati().join(FILE), "{").unwrap();
        fs::write(b.dati().join(CONFERMATA), "altra").unwrap();
        fs::create_dir(b.dati().join(format!("{DI_PRIMA}-4.tmp"))).unwrap();
        assert!(sostituisci(&b.dati(), &c, &b).is_err());
        assert_eq!((sul_disco(FILE), sul_disco(CONFERMATA)), (b"{".to_vec(), b"altra".to_vec()));
    }

    /// Una che si legge, ma cambiata da fuori e mai confermata, si sostituisce solo dopo averne tenuto una copia, uguale.
    #[test]
    fn copia_di_quella_cambiata_da_fuori() {
        let b = Banco::nuovo();
        let c = completa(&b);
        salva_con(&b.dati(), &c, &b).unwrap();
        let a_mano = |n: u32| {
            let cambiata = ConfigDisco { escluse: vec![], soglie: Soglie { doppioni_kb: 200 + n, ..c.soglie.clone() }, ..c.clone() };
            let byte = serde_json::to_vec(&cambiata).unwrap();
            fs::write(b.dati().join(FILE), &byte).unwrap();
            (cambiata, byte)
        };
        let copia = |n: u32| fs::read(b.dati().join(format!("disco.json.cambiato-{n}"))).ok();
        let (_, byte) = a_mano(1);
        torna_indietro(&b.dati(), &b).unwrap();
        assert_eq!((copia(1), pronta(&b)), (Some(byte), c.clone()));
        let (_, byte) = a_mano(2);
        sostituisci(&b.dati(), &ConfigDisco { copie: 3, ..c.clone() }, &b).unwrap();
        assert_eq!(copia(2), Some(byte));
        // Sostituita con sé stessa non si perde niente, e non si copia.
        let (cambiata, _) = a_mano(3);
        sostituisci(&b.dati(), &cambiata, &b).unwrap();
        assert_eq!((copia(3), pronta(&b)), (None, cambiata.clone()));
        // Nemmeno se la persona salva da isola.
        salva_con(&b.dati(), &c, &b).unwrap();
        assert_eq!(copia(3), None);
        // La copia non riesce: resta tutto com'è.
        let (_, byte) = a_mano(4);
        fs::create_dir(b.dati().join("disco.json.cambiato-3.tmp")).unwrap();
        let confermata = fs::read(b.dati().join(CONFERMATA)).unwrap();
        assert!(sostituisci(&b.dati(), &ConfigDisco { copie: 4, ..c.clone() }, &b).is_err() && torna_indietro(&b.dati(), &b).is_err());
        assert_eq!((fs::read(b.dati().join(FILE)).unwrap(), fs::read(b.dati().join(CONFERMATA)).unwrap()), (byte, confermata));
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
        let d = valida_destinazione(&format!(r"{}\", b.percorso("nuova").to_uppercase()), &c, None, &b).unwrap();
        assert_eq!((d.nome.as_str(), d.percorso.as_str(), d.volume), ("nuova", b.percorso("nuova").as_str(), b.volume.borrow().clone()));
        assert!(nomi(Path::new(&b.percorso("nuova"))).is_empty());
        assert_ne!(valida_destinazione(&d.percorso, &c, None, &b).unwrap().id, d.id);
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
            (vec![r"\\server\cartella".to_owned(), r"R:\cartella".into(), r"\\?\UNC\server\cartella".into()], "Per ora solo cartelle su questo PC. Questa è in rete"),
            (vec![r"E:\cartella".into(), b.percorso("fat")], "Per ora solo cartelle su questo PC. Questa è su un disco"),
            (vec![b.percorso("cloud-finto/a"), b.percorso("chissa"), b.percorso("nuvola/a")], "Questa cartella è sincronizzata"),
            (vec![b.percorso("sistema-finto/a"), b.percorso("progetto/a")], "Qui isola non mette file"),
            (vec![b.percorso("privata/a"), b.percorso("privata"), b.percorso("strada/a")], "Questa cartella è dentro una che hai escluso"),
            (vec![b.percorso("grande"), b.percorso("grande/scaricati"), b.percorso("altra")], "Questa cartella contiene «"),
            (vec![b.percorso("manca"), b.percorso("file")], "Questa cartella non c'è"),
            (vec!["cartella".into(), "C:/a".into(), r"C:\a\..\b".into(), String::new(), format!(r"\\?\{}", b.percorso("archivio")), r"\\.\C:\a".into()], "Questa cartella non si può usare"),
        ] {
            for dove in gruppo {
                let frase = valida_destinazione(&dove, &c, None, &b).unwrap_err();
                assert!(frase.starts_with(inizio), "{dove}: {frase}");
                if Path::new(&dove).starts_with(&b.base) && Path::new(&dove).is_dir() {
                    assert!(!nomi(Path::new(&dove)).iter().any(|n| n.contains("prova")), "{dove}");
                }
            }
            frasi.push(inizio);
        }
        frasi.dedup();
        assert_eq!(frasi.len(), 8);
        assert!(valida_destinazione(&b.percorso("montato"), &c, None, &b).is_err());
        assert!(!Path::new(&b.percorso("manca")).exists(), "non si crea");
        // Se la colpa è di un'esclusa sparita, lo si dice.
        let c = ConfigDisco { escluse: vec![b.percorso("sparita")], ..c };
        b.cartella("nuova");
        assert!(valida_destinazione(&b.percorso("nuova"), &c, None, &b).unwrap_err().contains("sparita"));
    }

    #[test]
    fn destinazione_dentro_una_guardata_ammessa() {
        let b = Banco::nuovo();
        let c = completa(&b);
        b.cartella("scaricati/ordinati");
        assert!(valida_destinazione(&b.percorso("scaricati/ordinati"), &c, None, &b).is_ok());
    }

    #[test]
    fn file_di_prova_sempre_tolto() {
        let b = Banco::nuovo();
        let dove = PathBuf::from(b.cartella("nuova"));
        let visto = std::cell::RefCell::new(None);
        prova_di_scrittura(&dove, &|p| {
            assert!(visto.borrow().is_none() || visto.borrow().as_deref() == Some(p));
            visto.replace(Some(p.to_owned()));
            disco::sistema::esiste(p)
        })
        .unwrap();
        assert!(visto.borrow().as_ref().unwrap().starts_with(&dove));
        assert!(nomi(&dove).is_empty());
        // Se lo tiene aperto un altro c'è ancora: si aspetta un attimo, e se non lo lascia lo si dice.
        for lascia in [true, false] {
            let file = dove.join("tenuto");
            let aperto = apri_di_prova(&file).unwrap();
            let altro = File::options().read(true).open(&file);
            let altro = altro.or_else(|_| File::options().read(true).share_mode(7).open(&file)).unwrap();
            drop(aperto);
            assert!(!matches!(disco::sistema::esiste(&file), Ok(false)));
            let altro = if lascia {
                std::thread::spawn(move || {
                    std::thread::sleep(Duration::from_millis(200));
                    drop(altro);
                });
                None
            } else {
                Some(altro)
            };
            assert_eq!(sparito(&file, &disco::sistema::esiste), lascia);
            drop(altro);
            assert!(nomi(&dove).is_empty());
        }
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
        let d = valida_destinazione(&b.percorso("nuova"), &c, None, &b).unwrap();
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
            Riduzione::EsclusaAltrove(Girata { percorso: segreto(), portava: Some(segreto()), porta: segreto() }),
            Riduzione::CloudAltrove(Girata { percorso: segreto(), portava: None, porta: segreto() }),
            Riduzione::GuardataAggiunta(segreto()),
            Riduzione::DestinazioneNuova { nome: segreto(), percorso: segreto() },
            Riduzione::DestinazioneCambiata { nome: segreto(), percorso: segreto() },
        ];
        let mut c = c;
        for extra in [&mut c.soglie.extra, &mut c.quando.extra, &mut c.extra] {
            extra.insert("domani".into(), "segreto".into());
        }
        let soli = format!("{:?} {:?}", c.soglie, c.quando);
        let l = Letta { config: c.clone(), veri: [(segreto(), segreto())].into(), oggi: [(segreto(), segreto())].into(), allineata: false, visto: Visto(segreto()) };
        let soli = format!("{soli} {:?}", protezioni(&c, Some(&l)));
        let ferma = |m| Lettura::Ferma(m, Visto(segreto()));
        let testo = format!("{soli} {d:?} {categoria:?} {:?} {:?} {:?}", Lettura::Pronta(l), ferma(MotivoFermo::Ridotta(r)), ferma(MotivoFermo::NonConfermata(Box::new(c))));
        assert!(!testo.contains("segreto"), "{testo}");
    }
}
