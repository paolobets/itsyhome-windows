//! La pagina Disco (I2, Task 8): che cosa si vede, tutto puro. Chi l'aggiorna e chi risponde è `ponte::con_disco`.
//!
//! I nomi passano da [`pulisci`] prima di arrivare a schermo, e si accorciano in mezzo: l'estensione resta sempre visibile, e il
//! testo intero lo dice il Narrator. Dall'interfaccia tornano solo le parole qui sotto, il segno di ciò che si vedeva e i numeri di
//! una riga o di una voce: mai un nome o un percorso.

use std::collections::{HashMap, HashSet};
use std::fmt;

use chrono::{DateTime, Local};
use disco_protocollo::ORE_RECENTE;
use slint::{Model, ModelRc, VecModel};

use super::disco::{com_e_andata, percorso_pulito, quali_file, QualeCartella, IMPOSTA};
use super::misura::{larghezza, Stile};
use crate::agente_disco::proposte::{nome_a_schermo, pulisci, quanto, Arrivo, Genere, Proposta};
use crate::agente_disco::registro::{Azione, Genere as GenereAzione, StatoAzione};
use crate::{
    DiscoDettaglioUi, DiscoIconaUi, DiscoPulsanteTipo, DiscoPulsanteUi, DiscoRigaUi, DiscoVistaUi, DiscoVoceTipo, DiscoVoceUi, Pannello, SintesiUi,
};

pub const FILTRO: &str = "disco.filtro";
pub const RIGA: &str = "disco.riga";
pub const VOCE: &str = "disco.voce";
pub const SI: &str = "disco.si";
pub const NO: &str = "disco.no";
pub const TARDI: &str = "disco.tardi";
/// Il secondo sì.
pub const CONFERMA: &str = "disco.conferma";
pub const ANNULLA: &str = "disco.annulla";
pub const CAMBIA: &str = "disco.cambia";
pub const VEDI: &str = "disco.vedi";
pub const RIMETTI: &str = "disco.rimetti";
/// Il controllo in corso.
pub const PAUSA: &str = "disco.pausa";
pub const RIPRENDI: &str = "disco.riprendi";
pub const FERMA: &str = "disco.ferma";
/// L'ordine in corso, e quello che aspetta.
pub const FERMA_ORDINE: &str = "disco.ferma-ordine";
pub const RITIRA: &str = "disco.ritira";
/// La risposta che non si è potuta scrivere.
pub const RIPROVA: &str = "disco.riprova";
/// Le impostazioni cambiate da fuori.
pub const CONFERMO: &str = "disco.confermo";
pub const COME_PRIMA: &str = "disco.come-prima";
pub const DA_CAPO: &str = "disco.da-capo";
pub const DA_CAPO_SI: &str = "disco.da-capo-si";
/// Una cartella protetta che non si trova: tutte e due aprono una conferma.
pub const DOVE_E: &str = "disco.dove-e";
pub const NON_PIU: &str = "disco.non-piu";
pub const RIPIEGO_SI: &str = "disco.ripiego-si";
/// L'elenco con questo segno si è visto tutto, fino in fondo; senza segno, non più.
pub const LETTO: &str = "disco.letto";
/// Una schermata più in giù: la fa il pannello, qui non arriva.
pub const SCORRI: &str = "disco.scorri";

/// Agisce sui file o sulle impostazioni: con un permesso di Claude davanti è spento.
pub fn agisce(id: &str) -> bool {
    [SI, CONFERMA, CONFERMO, COME_PRIMA, DA_CAPO, DA_CAPO_SI, RIMETTI, DOVE_E, NON_PIU, RIPIEGO_SI].contains(&id)
}

/// Risponde a ciò che si vede: vale solo col segno che era a schermo.
pub fn risponde(id: &str) -> bool {
    agisce(id) || [NO, TARDI, CAMBIA].contains(&id)
}

/// Quanto indietro va «Fatto», in secondi.
const FATTI: i64 = 30 * 24 * 3600;
/// Quanto spazio ha il nome nell'elenco, senza icona e valore, in px.
const LARGO_RIGA: f32 = 262.0;
/// Il nome di un file nel dettaglio, senza il suo valore.
const LARGO_VOCE: f32 = 360.0;
/// Il titolo del dettaglio, su due righe al più.
const LARGO_TITOLO: f32 = 560.0;

/// Ciò che si vede. `Debug` non mostra nomi.
#[derive(Clone, PartialEq)]
pub struct Pagina {
    pub sintesi: SintesiUi,
    pub vista: DiscoVistaUi,
    pub con_filtri: bool,
    pub fatto: bool,
    pub n_proposte: String,
    pub n_fatti: String,
    pub righe: Vec<DiscoRigaUi>,
    pub scelta: usize,
    pub piede: String,
    pub dettaglio: DiscoDettaglioUi,
    pub voci: Vec<DiscoVoceUi>,
    pub pulsanti: Vec<DiscoPulsanteUi>,
    pub avviso: String,
    pub riprova: bool,
}

impl Default for Pagina {
    fn default() -> Self {
        Self {
            // Mai l'`Image` vuota: non è uguale a se stessa.
            sintesi: SintesiUi { azione_icona: crate::pannello::icona("nessuna"), ..Default::default() },
            vista: DiscoVistaUi::Centro,
            con_filtri: false,
            fatto: false,
            n_proposte: String::new(),
            n_fatti: String::new(),
            righe: Vec::new(),
            scelta: 0,
            piede: String::new(),
            dettaglio: DiscoDettaglioUi { barra: -1.0, ..Default::default() },
            voci: Vec::new(),
            pulsanti: Vec::new(),
            avviso: String::new(),
            riprova: false,
        }
    }
}

impl fmt::Debug for Pagina {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Pagina").field("vista", &self.vista).field("fatto", &self.fatto).field("righe", &self.righe.len()).finish_non_exhaustive()
    }
}

fn riscrivi<T: Clone + PartialEq + 'static>(prima: ModelRc<T>, voci: &[T], scrivi: impl FnOnce(ModelRc<T>)) {
    match prima.as_any().downcast_ref::<VecModel<T>>() {
        Some(m) => {
            crate::ponte::aggiorna_modello(m, voci.to_vec());
        }
        None => scrivi(ModelRc::new(VecModel::from(voci.to_vec()))),
    }
}

/// Scrive la pagina, solo dove cambia. Se cambia di chi è il dettaglio il fuoco se ne va dai suoi pulsanti prima di ogni altro
/// evento.
pub fn scrivi(p: &Pannello, n: &Pagina) {
    let prima = p.get_disco_dettaglio();
    macro_rules! se_cambia {
        ($leggi:ident, $scrivi:ident, $v:expr) => {{
            let v = $v;
            if p.$leggi() != v {
                p.$scrivi(v);
            }
        }};
    }
    se_cambia!(get_disco_sintesi, set_disco_sintesi, n.sintesi.clone());
    se_cambia!(get_disco_vista, set_disco_vista, n.vista);
    se_cambia!(get_disco_con_filtri, set_disco_con_filtri, n.con_filtri);
    se_cambia!(get_disco_fatto, set_disco_fatto, n.fatto);
    se_cambia!(get_disco_n_proposte, set_disco_n_proposte, n.n_proposte.as_str().into());
    se_cambia!(get_disco_n_fatti, set_disco_n_fatti, n.n_fatti.as_str().into());
    riscrivi(p.get_disco_righe(), &n.righe, |m| p.set_disco_righe(m));
    riscrivi(p.get_disco_voci(), &n.voci, |m| p.set_disco_voci(m));
    riscrivi(p.get_disco_pulsanti(), &n.pulsanti, |m| p.set_disco_pulsanti(m));
    se_cambia!(get_disco_scelta, set_disco_scelta, n.scelta as i32);
    se_cambia!(get_disco_piede, set_disco_piede, n.piede.as_str().into());
    se_cambia!(get_disco_dettaglio, set_disco_dettaglio, n.dettaglio.clone());
    se_cambia!(get_disco_avviso, set_disco_avviso, n.avviso.as_str().into());
    se_cambia!(get_disco_avviso_riprova, set_disco_avviso_riprova, n.riprova);
    if prima.segno != n.dettaglio.segno {
        p.invoke_disco_nuovo(n.dettaglio.conferma, prima.chiave == n.dettaglio.chiave);
    }
}

/// Solo i numeri del controllo in corso, se è lui che si vede: il resto della pagina non si rifà a ogni notizia.
pub fn scrivi_avanzamento(p: &Pannello, file: u64, prima: Option<u64>) {
    let adesso = p.get_disco_dettaglio();
    if adesso.chiave == CORSO {
        let nuovo = numeri(adesso.clone(), file, prima);
        if nuovo != adesso {
            p.set_disco_dettaglio(nuovo);
        }
    }
}

pub fn pulsante(id: &str, testo: &str, tipo: DiscoPulsanteTipo) -> DiscoPulsanteUi {
    DiscoPulsanteUi { id: id.into(), testo: testo.into(), tipo, risponde: risponde(id), ..Default::default() }
}

/// Lo stesso, e per chi ascolta di che cosa parla: due proposte di fila hanno gli stessi pulsanti.
fn pulsante_di(id: &str, testo: &str, tipo: DiscoPulsanteTipo, che: &str) -> DiscoPulsanteUi {
    DiscoPulsanteUi { narratore: format!("{testo}: {che}").into(), ..pulsante(id, testo, tipo) }
}

fn a_destra(p: DiscoPulsanteUi) -> DiscoPulsanteUi {
    DiscoPulsanteUi { a_destra: true, ..p }
}

use DiscoPulsanteTipo::{Bianco, Neutro, Rosa};

/// Una frase al centro, coi suoi pulsanti. `chiave`: quale frase è.
pub fn centro(chiave: &str, frase: &str, sotto: &str, pulsanti: Vec<DiscoPulsanteUi>) -> Pagina {
    Pagina {
        dettaglio: DiscoDettaglioUi { chiave: chiave.into(), segno: chiave.into(), titolo: frase.into(), testo: sotto.into(), barra: -1.0, ..Default::default() },
        pulsanti,
        ..Default::default()
    }
}

const CORSO: &str = "corso";

fn numeri(d: DiscoDettaglioUi, file: u64, prima: Option<u64>) -> DiscoDettaglioUi {
    DiscoDettaglioUi {
        numero: migliaia(file).into(),
        numero_di: if file == 1 { "file guardato" } else { "file guardati" }.into(),
        barra: prima.filter(|p| *p > 0).map_or(-1.0, |p| (file as f32 / p as f32).min(0.98)),
        ..d
    }
}

pub fn prima_accensione() -> Pagina {
    centro(
        "inizio",
        "Quali cartelle posso guardare?",
        "Non sposto e non elimino niente senza il tuo sì. Finché non scegli non leggo niente.",
        vec![pulsante(IMPOSTA, "Scegli le cartelle", Bianco)],
    )
}

/// Il controllo in corso. `prima`: quanti file aveva guardato l'ultimo, se si sa.
pub fn corso(file: u64, prima: Option<u64>, sospeso: bool) -> Pagina {
    let (id, testo) = if sospeso { (RIPRENDI, "Riprendi") } else { (PAUSA, "Pausa") };
    Pagina {
        vista: DiscoVistaUi::Corso,
        dettaglio: numeri(
            DiscoDettaglioUi {
                chiave: CORSO.into(),
                segno: CORSO.into(),
                titolo_intero: if sospeso { "Controllo sospeso" } else { "Controllo in corso" }.into(),
                testo: "Legge soltanto: non sposta e non elimina niente.".into(),
                ..Default::default()
            },
            file,
            prima,
        ),
        pulsanti: vec![pulsante(id, testo, Neutro), pulsante(FERMA, "Ferma", Neutro)],
        ..Default::default()
    }
}

fn migliaia(n: u64) -> String {
    let cifre = n.to_string();
    let mut fuori = String::new();
    for (i, c) in cifre.chars().enumerate() {
        if i > 0 && (cifre.len() - i).is_multiple_of(3) {
            fuori.push('.');
        }
        fuori.push(c);
    }
    fuori
}

const PERCHE_SPENTO: &str = "si accende quando hai visto tutto l'elenco";

/// Le impostazioni cambiate da fuori, tutte: si dice di sì solo a ciò che si è letto. «Confermo» nasce spento: lo accende
/// [`Pagina::letta`].
pub fn scelta(chiave: &str, frase: &str, sotto: &str, cambiate: &[String], pulsanti: Vec<DiscoPulsanteUi>) -> Pagina {
    let mut p = centro(chiave, frase, sotto, pulsanti);
    if !cambiate.is_empty() {
        p.vista = DiscoVistaUi::Scelta;
        p.voci = cambiate.iter().map(|c| voce_testo(c, c)).collect();
    }
    if let Some(b) = p.pulsanti.iter_mut().find(|b| b.id == CONFERMO) {
        (b.spento, b.narratore) = (true, format!("Confermo: {PERCHE_SPENTO}").into());
        p.dettaglio.da_leggere = true;
        p.dettaglio.perche = format!("«Confermo» {PERCHE_SPENTO}.").into();
        p.pulsanti.push(DiscoPulsanteUi { narratore: "Scorri: mostra il resto dell'elenco".into(), ..pulsante(SCORRI, "Scorri", Neutro) });
    }
    p
}

impl Pagina {
    /// Mette nel segno i comandi che si vedono: posto, nome, accesi o spenti. Così nessun posto cambia comando sotto lo stesso
    /// segno, e chi ha premuto per quello di prima non risponde a quello nuovo. Va chiamata dopo ogni modifica ai pulsanti.
    /// Non conta ciò che cambia leggendo l'elenco fino in fondo, che è la persona a farlo: «Scorri», e «Confermo» spento finché
    /// non si è letto. `sospesa`: è spento comunque, letto o no.
    pub fn firma(&mut self, sospesa: bool) {
        let da_leggere = !sospesa && !self.dettaglio.perche.is_empty();
        let comandi: Vec<_> = self
            .pulsanti
            .iter()
            .enumerate()
            .filter(|(_, b)| !b.id.is_empty() && b.id != SCORRI)
            .map(|(i, b)| (i, b.id.as_str(), b.testo.as_str(), b.spento && !(da_leggere && b.id == CONFERMO)))
            .collect();
        let che = self.dettaglio.segno.split('~').next().unwrap_or_default();
        self.dettaglio.segno = format!("{che}~{}", impronta(&comandi)).into();
    }

    /// L'elenco si è visto tutto.
    pub fn letta(mut self) -> Self {
        self.pulsanti.retain(|b| b.id != SCORRI);
        for b in self.pulsanti.iter_mut().filter(|b| b.id == CONFERMO) {
            (b.spento, b.narratore) = Default::default();
        }
        self.dettaglio.perche = Default::default();
        self
    }
}

/// La seconda conferma di «Ricomincia». `quale`: le impostazioni che si vedevano.
pub fn da_capo(quale: &str) -> Pagina {
    let mut p = centro(
        "da-capo",
        "Ricominciare da capo?",
        "Guarderò Download, Desktop, Documenti, Immagini e Video. Le cartelle escluse e quelle nel cloud segnate da te andranno aggiunte di nuovo. Di ciò che c'era tengo una copia.",
        vec![Default::default(), pulsante(ANNULLA, "Annulla", Neutro), pulsante(DA_CAPO_SI, "Ricomincia", Rosa)],
    );
    p.dettaglio.conferma = true;
    p.dettaglio.segno = format!("da-capo#{quale}!").into();
    p
}

/// La conferma per una cartella protetta che non si trova: non proteggerla più, o proteggere `nuova` al suo posto.
pub fn ripiego(quale: QualeCartella, percorso: &str, nuova: Option<&str>) -> Pagina {
    let (cloud, nome) = (quale == QualeCartella::Cloud, nome_a_schermo(percorso));
    let quella = format!("È «{}».", percorso_pulito(percorso));
    let (frase, sotto, si) = match nuova {
        Some(n) => {
            let prima = if cloud { "Quella di prima perde il segno: se torna, i suoi file mi sembreranno solo di questo PC." } else { "Quella di prima non sarà più esclusa: se torna, potrò leggerla." };
            (format!("Al posto di «{nome}» usare «{}»?", nome_a_schermo(n)), format!("Da «{}» a «{}». {prima}", percorso_pulito(percorso), percorso_pulito(n)), "Usa questa")
        }
        None if cloud => (format!("Togliere il segno a «{nome}»?"), format!("{quella} Se torna, i suoi file mi sembreranno solo di questo PC, e potrò proporti di spostarli o toglierli."), "Togli il segno"),
        None => (format!("Non escludere più «{nome}»?"), format!("{quella} Se torna potrò leggerla, e proporti di spostare o togliere i suoi file."), "Non escluderla più"),
    };
    let di = impronta(&(cloud, percorso, nuova));
    let mut p = centro(&format!("ripiego-{di}"), &frase, &sotto, vec![Default::default(), pulsante(ANNULLA, "Annulla", Neutro), pulsante(RIPIEGO_SI, si, Rosa)]);
    p.dettaglio.conferma = true;
    p.dettaglio.segno = format!("ripiego-{di}!").into();
    p
}

// ─── Nomi, luoghi e ore ──────────────────────────────────────────────────────────────────────────

/// Il testo intero se sta in `massimo` px, se no con «…» in mezzo: la fine resta, estensione compresa.
pub fn nel_mezzo(testo: &str, stile: Stile, massimo: f32) -> String {
    if larghezza(testo, stile) <= massimo {
        return testo.into();
    }
    let c: Vec<char> = testo.chars().collect();
    let estensione = c.iter().rev().position(|c| *c == '.').map_or(0, |n| n + 1).min(12);
    // Due parti d'inizio e una di fine; la fine mai meno dell'estensione e di tre caratteri.
    let composto = |tolti: usize| {
        let restano = c.len() - tolti;
        let coda = (restano / 3).max(estensione + 3).min(restano);
        c[..restano - coda].iter().chain(&['…']).chain(&c[c.len() - coda..]).collect::<String>()
    };
    // Più se ne toglie più è stretto: si cerca a metà.
    let (mut poco, mut basta) = (0, c.len());
    while basta - poco > 1 {
        let meta = (poco + basta) / 2;
        if larghezza(&composto(meta), stile) <= massimo { basta = meta } else { poco = meta }
    }
    if basta < c.len() { composto(basta) } else { "…".into() }
}

fn nome(p: &str, massimo: f32) -> String {
    nel_mezzo(&nome_a_schermo(p), Stile::NomeBloccante, massimo)
}

/// Il nome intero, per chi ascolta.
fn nome_intero(p: &str) -> String {
    pulisci(p.rsplit('\\').next().unwrap_or(p))
}

fn cartella_di(p: &str) -> &str {
    p.rsplit_once('\\').map_or(p, |(c, _)| c)
}

/// Dove sta una cartella, in breve: «Documenti › Fatture» sotto la cartella dell'utente (`casa`, vuota se non si sa),
/// «D: › Archivio» altrove, con «…» al posto di ciò che manca. Fuori si comincia sempre dal disco: non si confondono.
fn luogo(cartella: &str, casa: &str) -> String {
    luogo_fino_a(cartella, casa, 2)
}

/// Le ultime `quante` cartelle; col massimo tutte, senza accorciare i nomi.
fn luogo_fino_a(cartella: &str, casa: &str, quante: usize) -> String {
    let parti = |p: &str| p.split('\\').filter(|p| !p.is_empty()).map(str::to_owned).collect::<Vec<_>>();
    let (tutte, sua) = (parti(cartella), parti(casa));
    let dentro = !sua.is_empty() && tutte.len() >= sua.len() && tutte.iter().zip(&sua).all(|(a, b)| a.to_lowercase() == b.to_lowercase());
    let (disco, resto) = match (dentro, tutte.split_first()) {
        (true, _) => (None, &tutte[sua.len()..]),
        (false, Some((d, r))) => (Some(if cartella.starts_with(r"\\") { format!(r"\\{}", pulisci(d)) } else { pulisci(d) }), r),
        (false, None) => (None, &tutte[..]),
    };
    if dentro && resto.is_empty() {
        return "La tua cartella".into();
    }
    let ultime = &resto[resto.len().saturating_sub(quante)..];
    let mancano = (resto.len() > quante).then(|| "…".to_owned());
    let largo = if quante == usize::MAX { f32::MAX } else { 170.0 };
    disco.into_iter().chain(mancano).chain(ultime.iter().map(|p| nel_mezzo(&pulisci(p), Stile::NomeBloccante, largo))).collect::<Vec<_>>().join(" › ")
}

/// Un testo diverso per ognuno. `livelli`: come si dice, dal più corto al più preciso. Chi si legge come un altro passa al
/// livello dopo; se non basta nemmeno l'ultimo si contano.
fn distingui(quanti: usize, livelli: &[&dyn Fn(usize) -> String]) -> Vec<String> {
    let mut a: Vec<usize> = vec![0; quanti];
    let mut testi: Vec<String> = (0..quanti).map(livelli[0]).collect();
    loop {
        let mut volte: HashMap<&str, usize> = HashMap::new();
        testi.iter().for_each(|t| *volte.entry(t).or_default() += 1);
        let uguali: Vec<usize> = (0..quanti).filter(|i| volte[testi[*i].as_str()] > 1).collect();
        if uguali.is_empty() {
            return testi;
        }
        let salgono: Vec<usize> = uguali.iter().copied().filter(|i| a[*i] + 1 < livelli.len()).collect();
        for i in &salgono {
            a[*i] += 1;
            testi[*i] = livelli[a[*i]](*i);
        }
        if salgono.is_empty() {
            let mut n = 0;
            let mut presi: HashSet<String> = testi.iter().cloned().collect();
            for i in uguali {
                let t = livelli[a[i]](i);
                testi[i] = std::iter::repeat_with(|| {
                    n += 1;
                    format!("{t} ({n})")
                })
                .find(|t| !presi.contains(t))
                .unwrap_or_default();
                presi.insert(testi[i].clone());
            }
            return testi;
        }
    }
}

/// Se nel percorso c'è qualcosa che non si vede lo dice: senza, due si leggerebbero uguali.
fn segnato(p: &str, come: String) -> String {
    if percorso_pulito(p) == p { come } else { format!("{come} (il nome ha caratteri che non si vedono)") }
}

/// Un file per intero: nome e tutte le sue cartelle.
fn per_intero(p: &str, casa: &str) -> String {
    format!("{} — {}", nome_intero(p), luogo_fino_a(cartella_di(p), casa, usize::MAX))
}

/// I file, ognuno col suo nome e diverso dagli altri. `luoghi`: anche la cartella, perché non è una sola. `massimo`: px del nome.
fn nomi_diversi(percorsi: &[&str], massimo: f32, luoghi: bool, casa: &str) -> Vec<String> {
    let corto = |i: usize| nome(percorsi[i], massimo);
    let dove = |i: usize| format!("{} — {}", corto(i), luogo(cartella_di(percorsi[i]), casa));
    let dove_intero = |i: usize| format!("{} — {}", corto(i), luogo_fino_a(cartella_di(percorsi[i]), casa, usize::MAX));
    let intero = |i: usize| per_intero(percorsi[i], casa);
    let segno = |i: usize| segnato(percorsi[i], intero(i));
    if luoghi { distingui(percorsi.len(), &[&dove, &dove_intero, &intero, &segno]) } else { distingui(percorsi.len(), &[&corto, &dove, &dove_intero, &intero, &segno]) }
}

/// Lo stesso per chi ascolta: nome e cartella, per intero.
fn detti_diversi(percorsi: &[&str]) -> Vec<String> {
    let detto = |i: usize| format!("{}, in {}", nome_intero(percorsi[i]), percorso_pulito(cartella_di(percorsi[i])));
    distingui(percorsi.len(), &[&detto, &|i| segnato(percorsi[i], detto(i))])
}

/// Le cartelle fra cui scegliere, o quelle delle copie fra cui scegliere (`file`).
fn luoghi_diversi(percorsi: &[&str], file: bool, casa: &str) -> Vec<String> {
    let corto = |i: usize| luogo(if file { cartella_di(percorsi[i]) } else { percorsi[i] }, casa);
    let tutto = |i: usize| luogo_fino_a(if file { cartella_di(percorsi[i]) } else { percorsi[i] }, casa, usize::MAX);
    let dove = |i: usize| format!("{} — {}", nome(percorsi[i], 240.0), corto(i));
    let intero = |i: usize| per_intero(percorsi[i], casa);
    let segno = |i: usize| segnato(percorsi[i], if file { intero(i) } else { tutto(i) });
    if file { distingui(percorsi.len(), &[&corto, &tutto, &dove, &intero, &segno]) } else { distingui(percorsi.len(), &[&corto, &tutto, &segno]) }
}

/// Quante cartelle diverse, senza badare alle maiuscole.
fn quante_cartelle<'a>(percorsi: impl Iterator<Item = &'a str>) -> usize {
    percorsi.map(|p| cartella_di(p).to_lowercase()).collect::<HashSet<_>>().len()
}

/// «Da»: la cartella, o quante sono.
fn da_dove(d: &mut DiscoDettaglioUi, percorsi: &[&str], casa: &str) {
    let Some(primo) = percorsi.first() else { return };
    match quante_cartelle(percorsi.iter().copied()) {
        1 => (d.da, d.da_intero) = (luogo(cartella_di(primo), casa).into(), percorso_pulito(cartella_di(primo)).into()),
        n => (d.da, d.da_intero) = (format!("{n} cartelle diverse").into(), format!("{n} cartelle diverse").into()),
    }
}

/// Una riga dell'elenco ancora da confrontare con le altre.
pub struct Riga {
    id: String,
    icona: DiscoIconaUi,
    valore: String,
    /// Ciò che viene prima del nome, e il nome da accorciare se non ci sta (vuoto = niente nome).
    testo: String,
    percorso: String,
    detto: String,
    /// Che cosa la distingue da una uguale: in breve e per intero.
    accanto: (String, String),
    /// `accanto` si dice anche se la riga è la sola così.
    sempre: bool,
}

/// Le righe, nessuna uguale a un'altra, ognuna larga quanto il suo posto.
pub fn righe(r: &[Riga]) -> Vec<DiscoRigaUi> {
    let largo = |t: &str| larghezza(t, Stile::NomeBloccante);
    let scritta = |i: usize, dopo: &str| {
        let r = &r[i];
        let resto = LARGO_RIGA - largo(&format!("{}{}{dopo}", r.testo, r.valore)) - if r.percorso.is_empty() { 0.0 } else { largo("«»") };
        if r.percorso.is_empty() { format!("{}{dopo}", r.testo) } else { format!("{}«{}»{dopo}", r.testo, nome(&r.percorso, resto)) }
    };
    // Il luogo prende al più metà del posto: il nome resta riconoscibile.
    let accanto = |i: usize| {
        if r[i].accanto.0.is_empty() {
            return scritta(i, "");
        }
        let posto = (LARGO_RIGA - largo(&format!("{}{} — ", r[i].testo, r[i].valore))) * if r[i].percorso.is_empty() { 1.0 } else { 0.5 };
        scritta(i, &format!(" — {}", nel_mezzo(&r[i].accanto.0, Stile::NomeBloccante, posto.max(40.0))))
    };
    let base = |i: usize| if r[i].sempre { accanto(i) } else { scritta(i, "") };
    // Se nemmeno il luogo basta si contano, col numero dentro lo spazio: quante uguali ci sono fin lì.
    let quante = std::cell::OnceCell::new();
    let contate = |i: usize| {
        let quante: &Vec<usize> = quante.get_or_init(|| {
            let mut viste: HashMap<String, usize> = HashMap::new();
            (0..r.len())
                .map(|j| {
                    let n = viste.entry(accanto(j)).or_default();
                    *n += 1;
                    *n
                })
                .collect()
        });
        scritta(i, &format!(" ({})", quante[i]))
    };
    let testi = distingui(r.len(), &[&base, &accanto, &contate]);
    let detto = |i: usize| format!("{}{}{}", r[i].detto, if r[i].accanto.1.is_empty() { "" } else { ", " }, r[i].accanto.1);
    let detti = distingui(r.len(), &[&|i| if r[i].sempre { detto(i) } else { r[i].detto.clone() }, &detto]);
    r.iter()
        .zip(testi.into_iter().zip(detti))
        .map(|(r, (nome, detto))| DiscoRigaUi {
            id: r.id.as_str().into(),
            icona: r.icona,
            narratore: if r.valore.is_empty() { detto } else { format!("{detto}, {}", r.valore) }.into(),
            nome: nome.into(),
            valore: r.valore.as_str().into(),
        })
        .collect()
}

fn locale(t: i64) -> Option<DateTime<Local>> {
    DateTime::from_timestamp(t, 0).map(|d| d.with_timezone(&Local))
}

/// «oggi», «ieri», «28/12/26».
fn giorno(t: i64, adesso: i64) -> String {
    let (Some(d), Some(a)) = (locale(t), locale(adesso)) else { return "—".into() };
    match (a.date_naive() - d.date_naive()).num_days() {
        0 => "oggi".into(),
        1 => "ieri".into(),
        _ => d.format("%d/%m/%y").to_string(),
    }
}

/// «oggi alle 14:32», «il 28/12/26 alle 14:32».
pub fn quando(t: i64, adesso: i64) -> String {
    let g = giorno(t, adesso);
    let ora = locale(t).map(|d| d.format("%H:%M").to_string()).unwrap_or_default();
    if g.contains('/') { format!("il {g} alle {ora}") } else { format!("{g} alle {ora}") }
}

fn data(t: i64) -> String {
    locale(t).map(|d| d.format("%d/%m/%y").to_string()).unwrap_or_default()
}

fn maiuscola(t: &str) -> String {
    let mut c = t.chars();
    c.next().map(|p| p.to_uppercase().chain(c).collect()).unwrap_or_default()
}

fn file(n: usize) -> String {
    if n == 1 { "1 file".into() } else { format!("{n} file") }
}

fn voce_testo(testo: &str, narratore: &str) -> DiscoVoceUi {
    DiscoVoceUi { testo: testo.into(), narratore: narratore.into(), ..Default::default() }
}

/// Le voci di questi file, fra tutti quelli della proposta: anche chi non è in elenco non si deve confondere.
fn voci_file(tutti: &[&str], quali: &[usize], luoghi: bool, casa: &str, valore: impl Fn(usize) -> String) -> Vec<DiscoVoceUi> {
    // Il valore è in mono da 12 px.
    let largo = quali.iter().map(|i| valore(*i).chars().count()).max().unwrap_or(0) as f32 * 7.4;
    let (testi, detti) = (nomi_diversi(tutti, LARGO_VOCE - largo, luoghi, casa), detti_diversi(tutti));
    quali.iter().map(|i| DiscoVoceUi { valore: valore(*i).into(), ..voce_testo(&testi[*i], &format!("{}, {}", detti[*i], valore(*i))) }).collect()
}

// ─── Le proposte ─────────────────────────────────────────────────────────────────────────────────

/// Che cosa si vede di una proposta oltre a lei.
#[derive(Default, Clone, Copy)]
pub struct Scelta<'a> {
    /// La cartella dell'utente.
    pub casa: &'a str,
    /// La copia che resta, se la persona ne ha scelta una.
    pub tieni: Option<usize>,
    /// Le altre cartelle in cui si può spostare.
    pub mete: &'a [Arrivo],
    /// Quella scelta per questa volta.
    pub altrove: Option<&'a Arrivo>,
    /// Si stanno scegliendo.
    pub cambia: bool,
    /// Si aspetta il secondo sì.
    pub conferma: bool,
}

/// `altrove`: la cartella scelta per questa volta, che la riga dice sempre.
pub fn riga_proposta(i: usize, p: &Proposta, altrove: Option<&Arrivo>) -> Riga {
    let n = p.file.len();
    let primo = p.file.first().map_or("", |f| f.percorso.as_str());
    let da = cartella_di(primo);
    let (icona, testo, citato) = match p.genere {
        Genere::Installer if n == 1 => (DiscoIconaUi::Pacco, "1 installer già installato".into(), false),
        Genere::Installer => (DiscoIconaUi::Pacco, format!("{n} installer già installati"), false),
        Genere::Doppioni => (DiscoIconaUi::Copie, format!("{n} copie di "), true),
        Genere::Versioni => (DiscoIconaUi::Strati, format!("{n} versioni di "), true),
        Genere::Sposta => (DiscoIconaUi::Documento, format!("{} in {}", file(n), nome(da, 130.0)), false),
    };
    let detto = if citato { format!("{testo}«{}»", nome_intero(primo)) } else { testo.clone() };
    let accanto = match altrove.or(p.dove.as_ref()) {
        // Le cartelle d'arrivo sono ciò che distingue due spostamenti dallo stesso posto.
        Some(d) if p.genere == Genere::Sposta => (format!("verso {}", nome_a_schermo(&d.cartella)), format!("verso {}", percorso_pulito(&d.cartella))),
        // Nella riga c'è posto per una cartella sola.
        _ => (nome_a_schermo(da), format!("in {}", percorso_pulito(da))),
    };
    Riga { id: format!("p{i}"), icona, valore: quanto(p.byte), testo, percorso: if citato { primo.into() } else { String::new() }, detto, accanto, sempre: altrove.is_some() }
}

/// I file che un sì toglierebbe, e quanto pesano.
fn da_togliere(p: &Proposta, resta: Option<usize>) -> (Vec<usize>, u64) {
    let quali: Vec<usize> = (0..p.file.len()).filter(|i| !p.nel_cloud.contains(i) && Some(*i) != resta).collect();
    let byte = quali.iter().map(|i| p.file[*i].byte).sum();
    (quali, byte)
}

/// Un numero al posto di un percorso: il segno esce dalla pagina.
pub fn impronta(che: &impl std::hash::Hash) -> String {
    let mut h = std::hash::DefaultHasher::new();
    che.hash(&mut h);
    format!("{:x}", std::hash::Hasher::finish(&h))
}

/// Il dettaglio di una proposta, le sue voci e i suoi pulsanti.
pub fn proposta(p: &Proposta, s: &Scelta<'_>) -> (DiscoDettaglioUi, Vec<DiscoVoceUi>, Vec<DiscoPulsanteUi>) {
    let n = p.file.len();
    let tutti: Vec<&str> = p.file.iter().map(|f| f.percorso.as_str()).collect();
    let primo = tutti.first().copied().unwrap_or_default();
    let resta = if p.genere == Genere::Doppioni { s.tieni.or(p.tieni) } else { None };
    let (vanno, byte) = da_togliere(p, resta);
    let mut segno = p.chiave.clone();
    if let Some(i) = s.tieni.or(p.tieni) {
        segno += &format!("#c{i}");
    }
    if let Some(a) = s.altrove {
        segno += &format!("#m{}", impronta(&(&a.destinazione, &a.cartella)));
    }
    if s.conferma {
        segno.push('!');
    }
    let mut d = DiscoDettaglioUi { chiave: p.chiave.as_str().into(), segno: segno.into(), barra: -1.0, ..Default::default() };
    da_dove(&mut d, &tutti, s.casa);
    let sparsi = quante_cartelle(tutti.iter().copied()) > 1;
    // Una cartella sola si apre: se sono di più si dice quale.
    let apre = |che: &str| if sparsi { format!("«{che}» apre solo la prima: {}.", luogo_fino_a(cartella_di(primo), s.casa, usize::MAX)) } else { String::new() };
    let elenco = |quali: &[usize], luoghi: bool| voci_file(&tutti, quali, luoghi, s.casa, |i| quanto(p.file[i].byte));
    if s.conferma {
        d.conferma = true;
        d.titolo = format!("Mettere nel Cestino {}, {}?", file(vanno.len()), quanto(byte)).into();
        d.testo = format!("Finché {} nel Cestino, e per 30 giorni, puoi {} a posto da «Fatto».", if vanno.len() == 1 { "resta" } else { "restano" }, rimetterli(vanno.len())).into();
        let doppioni = p.genere == Genere::Doppioni;
        // Le copie hanno spesso lo stesso nome: si dice sempre da dove, e chi resta non si legge come chi va.
        let (testi, detti) = (nomi_diversi(&tutti, LARGO_VOCE - 70.0, doppioni || sparsi, s.casa), detti_diversi(&tutti));
        let mut che = format!("{}, {}", file(vanno.len()), quanto(byte));
        if let Some(r) = resta.filter(|r| *r < n) {
            d.nota = format!("Resta: {}.", testi[r]).into();
            d.nota_intera = format!("Resta: {}.", detti[r]).into();
            che += &format!("; resta {}", detti[r]);
            (d.da, d.da_intero) = Default::default();
        }
        let voce = |i: &usize| {
            let v = quanto(p.file[*i].byte);
            DiscoVoceUi { valore: v.as_str().into(), ..voce_testo(&testi[*i], &format!("{}, {v}", detti[*i])) }
        };
        let voci = vanno.iter().map(voce).collect();
        let pulsanti = vec![Default::default(), a_destra(pulsante(ANNULLA, "Annulla", Neutro)), a_destra(pulsante_di(CONFERMA, "Metti nel Cestino", Rosa, &che))];
        return (d, voci, pulsanti);
    }
    let no = |che: &str| pulsante_di(NO, "No", Neutro, che);
    let tardi = |che: &str| pulsante_di(TARDI, "Più tardi", Neutro, che);
    match p.genere {
        Genere::Sposta => {
            let dove = s.altrove.map(|m| m.cartella.as_str()).or(p.dove.as_ref().map(|a| a.cartella.as_str())).unwrap_or_default();
            (d.a, d.a_intero) = (luogo(dove, s.casa).into(), percorso_pulito(dove).into());
            let chi = |nome: String| if n == 1 { format!("«{nome}»") } else { file(n) };
            d.titolo = format!("Sposta {} in {}", chi(nome(primo, LARGO_TITOLO - 260.0)), nome(dove, 170.0)).into();
            d.titolo_intero = format!("Sposta {} in {}", chi(nome_intero(primo)), nome_intero(dove)).into();
            let che = format!("{}, da {} a {}", chi(nome_intero(primo)), d.da_intero, percorso_pulito(dove));
            let date = p.file.iter().map(|f| f.modificato);
            let (prima, ultima) = (data(date.clone().min().unwrap_or_default()), data(date.max().unwrap_or_default()));
            d.testo = if prima == ultima { format!("Data di modifica: {prima}.") } else { format!("Modificati fra il {prima} e il {ultima}.") }.into();
            d.nota = "Resta sullo stesso disco: ordina, non libera spazio.".into();
            let mut voci = elenco(&vanno, sparsi);
            if s.cambia {
                let di_serie = p.dove.iter().map(|a| a.cartella.as_str());
                let tutte: Vec<&str> = di_serie.chain(s.mete.iter().map(|m| m.cartella.as_str())).collect();
                let scelta = s.altrove.and_then(|m| s.mete.iter().position(|x| x == m)).map_or(0, |i| i + 1);
                let detti = distingui(tutte.len(), &[&|i| percorso_pulito(tutte[i]), &|i| segnato(tutte[i], percorso_pulito(tutte[i]))]);
                voci = luoghi_diversi(&tutte, false, s.casa)
                    .into_iter()
                    .zip(detti)
                    .enumerate()
                    .map(|(i, (testo, detto))| DiscoVoceUi {
                        id: format!("m{i}").into(),
                        tipo: DiscoVoceTipo::Scelta,
                        testo: testo.into(),
                        scelta: i == scelta,
                        narratore: detto.into(),
                        ..Default::default()
                    })
                    .collect();
                (d.sceglibili, d.voce_scelta) = (voci.len() as i32, scelta as i32);
                // Dove va lo dice già la cartella scelta: il posto serve alle altre.
                (d.testo, d.nota, d.a, d.a_intero) = Default::default();
            }
            let mut pulsanti = vec![pulsante_di(SI, "Sì, sposta", Bianco, &che), no(&che), tardi(&che)];
            if !s.mete.is_empty() && !s.cambia {
                pulsanti.push(DiscoPulsanteUi { narratore: "Cambia la cartella d'arrivo".into(), ..a_destra(pulsante(CAMBIA, "Cambia", Neutro)) });
            }
            (d, voci, pulsanti)
        }
        Genere::Installer => {
            d.titolo = format!("Metti nel Cestino {}", if n == 1 { "1 installer".into() } else { format!("{n} installer") }).into();
            d.testo = if n == 1 { "Il programma è già installato, alla stessa versione o a una più nuova." } else { "I programmi sono già installati, alla stessa versione o a una più nuova." }.into();
            d.nota = format!("{}, liberi quando svuoti il Cestino. {}", quanto(byte), apre("Vedi i file")).trim_end().into();
            let che = format!("{}, {}, da {}", if n == 1 { format!("«{}»", nome_intero(primo)) } else { format!("{n} installer") }, quanto(byte), d.da_intero);
            let pulsanti = vec![pulsante_di(SI, "Sì, nel Cestino", Bianco, &che), no(&che), tardi(&che), a_destra(pulsante(VEDI, "Vedi i file", Neutro))];
            (d, elenco(&vanno, sparsi), pulsanti)
        }
        Genere::Doppioni => {
            let titolo = |nome: String| if vanno.is_empty() { format!("{n} copie di «{nome}»") } else { format!("Tieni una copia di «{nome}»") };
            (d.titolo, d.titolo_intero) = (titolo(nome(primo, LARGO_TITOLO - 200.0)).into(), titolo(nome_intero(primo)).into());
            (d.da, d.da_intero) = Default::default();
            let mut testo = format!("{n} file identici da {}.", quanto(p.file.first().map_or(0, |f| f.byte)));
            match p.nel_cloud.len() {
                0 => {}
                1 => testo += " Una è nel cloud, o non si sa: isola non la tocca.",
                c => testo += &format!(" {c} sono nel cloud, o non si sa: isola non le tocca."),
            }
            if !vanno.is_empty() {
                testo += &format!(" Nel Cestino {}: {}.", if vanno.len() == 1 { "ne va uno".into() } else { format!("ne vanno {}", vanno.len()) }, quanto(byte));
            }
            d.testo = testo.into();
            let testi = luoghi_diversi(&tutti, true, s.casa);
            let interi = distingui(n, &[&|i| percorso_pulito(tutti[i]), &|i| segnato(tutti[i], percorso_pulito(tutti[i]))]);
            let voce = |i: usize| {
                let (f, nube, intero) = (&p.file[i], p.nel_cloud.contains(&i), &interi[i]);
                DiscoVoceUi {
                    id: format!("c{i}").into(),
                    tipo: if nube { DiscoVoceTipo::Nube } else { DiscoVoceTipo::Scelta },
                    testo: testi[i].as_str().into(),
                    valore: if nube { "resta lì".into() } else { data(f.modificato).into() },
                    scelta: Some(i) == resta,
                    narratore: if nube { format!("{intero}, nel cloud o non si sa: resta lì, isola non la tocca") } else { format!("Tieni {intero}, modificato il {}", data(f.modificato)) }.into(),
                }
            };
            // Per prima quella che resta comunque.
            let (nube, libere): (Vec<usize>, Vec<usize>) = (0..n).partition(|i| p.nel_cloud.contains(i));
            (d.prima, d.sceglibili) = (nube.len() as i32, libere.len() as i32);
            d.voce_scelta = d.prima + libere.iter().position(|i| Some(*i) == resta).unwrap_or(0) as i32;
            let voci = nube.into_iter().chain(libere).map(voce).collect();
            let che = format!("{n} copie di «{}», la prima in {}", nome_intero(primo), percorso_pulito(cartella_di(primo)));
            let mut pulsanti = match resta.filter(|r| *r < n && !vanno.is_empty()) {
                Some(r) => vec![pulsante_di(SI, "Sì, tieni questa", Bianco, &format!("{}; nel Cestino {}, {}", detti_diversi(&tutti)[r], file(vanno.len()), quanto(byte)))],
                None => Vec::new(),
            };
            pulsanti.extend([no(&che), tardi(&che)]);
            (d, voci, pulsanti)
        }
        Genere::Versioni => {
            let titolo = |nome: String| format!("{n} versioni di «{nome}»");
            (d.titolo, d.titolo_intero) = (titolo(nome(primo, LARGO_TITOLO - 160.0)).into(), titolo(nome_intero(primo)).into());
            // Il motore non legge i file recenti: quello più nuovo può non essere qui.
            d.testo = format!("Contenuto diverso: decidi tu. Escluse le ultime {ORE_RECENTE} ore.").into();
            // Se la cartella è una sola la dicono le voci, a chi ascolta: qui servono i tre nomi.
            (d.da, d.da_intero) = Default::default();
            d.nota = apre("Apri la cartella").into();
            let tutte: Vec<usize> = (0..n).collect();
            let voci = voci_file(&tutti, &tutte, sparsi, s.casa, |i| format!("{} · {}", data(p.file[i].modificato), quanto(p.file[i].byte)));
            let che = format!("{}, la prima in {}", titolo(nome_intero(primo)), percorso_pulito(cartella_di(primo)));
            (d, voci, vec![pulsante(VEDI, "Apri la cartella", Neutro), pulsante_di(NO, "Va bene così", Neutro, &che), tardi(&che)])
        }
    }
}

fn rimetterli(n: usize) -> &'static str {
    if n == 1 { "rimetterlo" } else { "rimetterli" }
}

// ─── Fatto ───────────────────────────────────────────────────────────────────────────────────────

/// Ciò che si è fatto con un sì solo.
pub struct Gruppo<'a> {
    /// Il più vecchio dei suoi numeri: dopo un «Rimetti» il gruppo può dividersi, e chi lo guardava lo ritrova.
    pub id: String,
    pub azioni: Vec<&'a Azione>,
}

/// La persona deve andare a vedere.
fn da_controllare(a: &Azione) -> bool {
    use disco_protocollo::azioni::Motivo;
    match a.stato {
        StatoAzione::NonSiSa | StatoAzione::Rifiutata(Motivo::EliminatoPerSempre) => true,
        StatoAzione::Rifiutata(_) => a.ora_in.is_some(),
        _ => false,
    }
}

/// Le azioni da mostrare, a gruppi, dalle più recenti: quelle degli ultimi 30 giorni, e quelle da controllare di qualunque
/// giorno. Quella di cui non si sa ancora niente (in corso) non c'è.
pub fn gruppi(azioni: &[Azione], adesso: i64) -> Vec<Gruppo<'_>> {
    let mut fuori: Vec<(u64, Gruppo<'_>)> = Vec::new();
    for a in azioni {
        let recente = (adesso - a.quando) < FATTI;
        if matches!(a.stato, StatoAzione::Cominciata | StatoAzione::Toccata) || !recente && !da_controllare(a) {
            continue;
        }
        // 0 = non ha fatto parte di nessun ordine: da sola.
        match fuori.iter_mut().find(|(o, _)| a.ordine != 0 && *o == a.ordine) {
            Some((_, g)) => g.azioni.push(a),
            None => fuori.push((a.ordine, Gruppo { id: String::new(), azioni: vec![a] })),
        }
    }
    let mut g: Vec<Gruppo<'_>> = fuori.into_iter().map(|(_, g)| g).collect();
    for g in &mut g {
        g.azioni.sort_by_key(|a| a.id);
        g.id = format!("a{}", g.azioni[0].id);
    }
    g.sort_by_key(|g| std::cmp::Reverse(g.azioni.iter().map(|a| (a.quando, a.id)).max()));
    g
}

/// Quali si possono rimettere: posto, misura e impronta si sanno.
pub fn da_rimettere(g: &Gruppo<'_>) -> Vec<(u64, String)> {
    g.azioni.iter().filter(|a| a.da_rimettere().is_some()).map(|a| (a.id, a.da.clone())).collect()
}

/// I file che si possono far vedere in Esplora file: non sono nel Cestino.
fn visibili(g: &Gruppo<'_>) -> Vec<String> {
    let dov_e = |a: &&Azione| match (&a.ora_in, a.stato) {
        (Some(p), _) if !nel_cestino(p) => Some(p.clone()),
        (None, StatoAzione::Rimessa) => Some(a.da.clone()),
        _ => None,
    };
    g.azioni.iter().filter_map(dov_e).collect()
}

/// Quello da far vedere: il primo.
pub fn da_vedere(g: &Gruppo<'_>) -> Option<String> {
    visibili(g).into_iter().next()
}

fn nel_cestino(p: &str) -> bool {
    p.split('\\').nth(1).is_some_and(|c| c.eq_ignore_ascii_case("$Recycle.Bin"))
}

fn titolo_gruppo(g: &Gruppo<'_>) -> String {
    let n = g.azioni.len();
    let quante = |che: fn(&&&Azione) -> bool| g.azioni.iter().filter(che).count();
    let cosa = match g.azioni[0].genere {
        GenereAzione::Installer => format!("{n} installer"),
        GenereAzione::Doppioni if n == 1 => "1 copia".into(),
        GenereAzione::Doppioni => format!("{n} copie"),
        GenereAzione::Sposta => file(n),
    };
    let cestino = g.azioni[0].genere != GenereAzione::Sposta;
    let (controllare, fatte, rimesse) = (quante(|a| da_controllare(a)), quante(|a| a.stato == StatoAzione::Fatta), quante(|a| a.stato == StatoAzione::Rimessa));
    let plurale = |uno: &'static str, tanti: &'static str| if n == 1 { uno } else { tanti };
    if controllare > 0 {
        format!("{} da controllare", file(controllare))
    } else if fatte == n {
        format!("{cosa} {}", if cestino { "nel Cestino" } else { plurale("spostato", "spostati") })
    } else if rimesse == n {
        format!("{} {} a posto", file(n), plurale("rimesso", "rimessi"))
    } else if fatte == 0 && rimesse == 0 {
        format!("{}: {}", file(n), if cestino { "non nel Cestino" } else { plurale("non spostato", "non spostati") })
    } else if fatte > 0 {
        format!("{fatte} di {} {}", file(n), if cestino { "nel Cestino" } else { "spostati" })
    } else {
        format!("{rimesse} di {} rimessi a posto", file(n))
    }
}

pub fn riga_fatto(g: &Gruppo<'_>, adesso: i64) -> Riga {
    let testo = titolo_gruppo(g);
    let icona = match g.azioni[0].genere {
        _ if g.azioni.iter().all(|a| a.stato == StatoAzione::Rimessa) => DiscoIconaUi::Cartella,
        GenereAzione::Sposta => DiscoIconaUi::Documento,
        GenereAzione::Installer | GenereAzione::Doppioni => DiscoIconaUi::Cestino,
    };
    let primo = &g.azioni[0].da;
    Riga {
        id: g.id.clone(),
        icona,
        valore: giorno(g.azioni.iter().map(|a| a.quando).max().unwrap_or_default(), adesso),
        detto: testo.clone(),
        testo,
        percorso: String::new(),
        accanto: (nome_intero(primo), percorso_pulito(primo)),
        sempre: false,
    }
}

/// Il dettaglio di un gruppo. `frase`: com'è andata l'azione col numero, se lo si è appena saputo. `rimetti`: falso se lo si sta
/// già facendo: il pulsante resta al suo posto, spento.
pub fn fatto(g: &Gruppo<'_>, frase: impl Fn(u64) -> Option<String>, rimetti: bool, adesso: i64, casa: &str) -> (DiscoDettaglioUi, Vec<DiscoVoceUi>, Vec<DiscoPulsanteUi>) {
    let n = g.azioni.len();
    let ora = g.azioni.iter().map(|a| a.quando).max().unwrap_or_default();
    let quali = da_rimettere(g);
    // Quanto pesa ciò che si è fatto, o ciò che si è rimesso: mai ciò che è rimasto dov'era.
    let pesa = |s: StatoAzione| g.azioni.iter().filter(|a| a.stato == s).map(|a| a.byte).sum::<u64>();
    let byte = [StatoAzione::Fatta, StatoAzione::Rimessa].into_iter().map(pesa).find(|b| *b > 0);
    let titolo = titolo_gruppo(g);
    let mut d = DiscoDettaglioUi {
        chiave: g.id.as_str().into(),
        segno: format!("{}#{}", g.id, impronta(&quali)).into(),
        titolo: titolo.as_str().into(),
        testo: format!("{}, con il tuo sì.{}", maiuscola(&quando(ora, adesso)), byte.map(|b| format!(" {}.", quanto(b))).unwrap_or_default()).into(),
        barra: -1.0,
        ..Default::default()
    };
    // Per primo ciò che la persona deve andare a vedere, poi ciò che non è riuscito.
    let mut ordinate = g.azioni.clone();
    ordinate.sort_by_key(|a| (!da_controllare(a), !matches!(a.stato, StatoAzione::Rifiutata(_))));
    let tutti: Vec<&str> = ordinate.iter().map(|a| a.da.as_str()).collect();
    da_dove(&mut d, &tutti, casa);
    let sparsi = quante_cartelle(tutti.iter().copied()) > 1;
    let dove = |i: usize| format!("{}, in {}", nome_intero(tutti[i]), percorso_pulito(cartella_di(tutti[i])));
    let detti = distingui(n, &[&|i| nome_intero(tutti[i]), &dove, &|i| segnato(tutti[i], dove(i))]);
    let voci = ordinate
        .iter()
        .zip(nomi_diversi(&tutti, 300.0, sparsi, casa).into_iter().zip(detti))
        .map(|(a, (testo, detto))| {
            let com_e = frase(a.id).or_else(|| com_e_andata(a, None)).unwrap_or_default();
            voce_testo(&format!("{testo}: {com_e}"), &format!("{detto}: {com_e}"))
        })
        .collect();
    let mut note = Vec::new();
    // Quelli della persona: col posto pieno quello perso è un altro.
    let persi = g.azioni.iter().filter(|a| a.stato == StatoAzione::Rifiutata(disco_protocollo::azioni::Motivo::EliminatoPerSempre) && a.ora_in.is_none()).count();
    match persi {
        0 => {}
        1 => note.push("1 file è eliminato per sempre.".to_owned()),
        p => note.push(format!("{p} file sono eliminati per sempre.")),
    }
    // Solo ciò che è davvero nel Cestino e si può rimettere.
    let nel_cestino = g.azioni.iter().filter(|a| a.stato == StatoAzione::Fatta && a.da_rimettere().is_some() && a.ora_in.as_deref().is_some_and(nel_cestino)).count();
    if nel_cestino == n {
        note.push(format!("Finché non svuoti il Cestino puoi {} a posto.", rimetterli(n)));
    } else if nel_cestino > 0 {
        note.push(format!("Finché non svuoti il Cestino puoi rimetterne a posto {nel_cestino}."));
    }
    let da_mostrare = visibili(g);
    if quante_cartelle(da_mostrare.iter().map(String::as_str)) > 1 {
        note.push(format!("«Vedi i file» apre solo la prima cartella: {}.", luogo_fino_a(cartella_di(&da_mostrare[0]), casa, usize::MAX)));
    }
    d.nota = note.join(" ").into();
    let mut pulsanti = Vec::new();
    if !quali.is_empty() {
        let testo = if quali.len() == n { "Rimetti a posto".into() } else { format!("Rimetti a posto {} di {n}", quali.len()) };
        let che = if rimetti { format!("{titolo}, da {}", d.da_intero) } else { "è già chiesto".into() };
        pulsanti.push(DiscoPulsanteUi { spento: !rimetti, ..pulsante_di(RIMETTI, &testo, Neutro, &che) });
    }
    if !da_mostrare.is_empty() {
        pulsanti.push(pulsante(VEDI, "Vedi i file", Neutro));
    }
    (d, voci, pulsanti)
}

/// Ciò che non è nemmeno partito: nel registro non c'è.
pub fn riga_non_fatto(i: usize, nome: &str) -> Riga {
    let testo = format!("Non fatto: {}", nel_mezzo(nome, Stile::NomeBloccante, 180.0));
    Riga { id: format!("n{i}"), icona: DiscoIconaUi::Documento, valore: String::new(), testo, percorso: String::new(), detto: format!("Non fatto: {nome}"), accanto: Default::default(), sempre: false }
}

pub fn non_fatto(i: usize, nome: &str, frase: &str) -> DiscoDettaglioUi {
    let titolo = quali_file(&[nome.to_owned()]);
    DiscoDettaglioUi { chiave: format!("n{i}").into(), segno: format!("n{i}").into(), titolo: "Non fatto".into(), titolo_intero: format!("Non fatto: {titolo}").into(), testo: titolo.into(), nota: frase.into(), barra: -1.0, ..Default::default() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use disco_protocollo::azioni::Motivo;

    use crate::ponte::con_disco::tests::azione;

    const ORA: i64 = 1_800_000_000;

    /// In mezzo, con l'estensione, e mai più largo del posto.
    #[test]
    fn si_accorcia_in_mezzo() {
        let lungo = format!("{}.tar.pdf", "Contratto molto lungo ".repeat(9));
        for massimo in [100.0, 160.0, 300.0] {
            let t = nel_mezzo(&lungo, Stile::NomeBloccante, massimo);
            assert!(larghezza(&t, Stile::NomeBloccante) <= massimo && t.starts_with('C') && t.contains('…') && t.ends_with(".pdf"), "{t}");
        }
        assert_eq!(nel_mezzo("a.pdf", Stile::NomeBloccante, 100.0), "a.pdf");
    }

    /// Direzione, a capo, larghezza zero: in nessun testo della pagina, nemmeno in quello per il Narrator.
    #[test]
    fn nessun_carattere_che_inganna() {
        use crate::agente_disco::config::{Girata, MotivoFermo, Riduzione};
        let male = "C:\\x\\cart\u{202E}ella\\fdp.\u{202E}exe\u{200B}\n.pdf";
        let mut a = azione(1, 1, "installer", "x", StatoAzione::Rifiutata(Motivo::EliminatoPerSempre));
        (a.da, a.ora_in, a.mosso_in) = (male.into(), Some(male.into()), Some(male.into()));
        let mut b = a.clone();
        (b.id, b.stato, b.ora_in) = (2, StatoAzione::NonSiSa, None);
        let due = [a, b];
        let g = gruppi(&due, ORA).remove(0);
        let mut testi = format!("{:?}{:?}", righe(&[riga_fatto(&g, ORA)]), fatto(&g, |_| None, true, ORA, ""));
        let prova = disco_protocollo::azioni::Prova { percorso: male.into(), byte: 1, modificato: 0, impronta: None };
        let arrivo = Arrivo { destinazione: "a".into(), cartella: male.into() };
        for genere in [Genere::Installer, Genere::Doppioni, Genere::Sposta, Genere::Versioni] {
            let p = Proposta { chiave: "k".into(), genere, file: vec![prova.clone(), prova.clone()], tieni: Some(0), nel_cloud: vec![], dove: Some(arrivo.clone()), byte: 2 };
            for (conferma, cambia) in [(false, false), (true, false), (false, true)] {
                testi += &format!("{:?}", proposta(&p, &Scelta { mete: std::slice::from_ref(&arrivo), conferma, cambia, ..Default::default() }));
            }
            testi += &format!("{:?}", righe(&[riga_proposta(0, &p, None)]));
        }
        let girata = Girata { percorso: male.into(), portava: Some(male.into()), porta: male.into() };
        for m in [
            MotivoFermo::Ridotta(vec![Riduzione::EsclusaAltrove(girata.clone())]),
            MotivoFermo::Ridotta(vec![Riduzione::DestinazioneNuova { nome: male.into(), percorso: male.into() }, Riduzione::CloudAltrove(girata)]),
        ] {
            testi += &format!("{:?}{:?}", super::super::disco::perche_fermo(&m), super::super::disco::che_cosa_e_cambiato(&m));
        }
        // Si dice di sì a una cartella precisa: non basta il suo nome.
        let aggiunta = MotivoFermo::Ridotta(vec![Riduzione::GuardataAggiunta(r"C:\x\Foto".into())]);
        assert!(super::super::disco::perche_fermo(&aggiunta).1.starts_with(r"È «C:\x\Foto»."));
        assert!(testi.contains("fdp.exe"), "{testi}");
        // `Debug` li scrive come `\u{202e}` e `\n`.
        for no in ["\u{202E}", "\u{200B}", r"\u{202e}", r"\u{200b}", r"\n"] {
            assert!(!testi.contains(no), "{no:?} in {testi}");
        }
    }

    /// O19: chi confronta le versioni deve sapere che l'ultima può mancare. Le altre proposte non ne hanno bisogno.
    #[test]
    fn versioni_senza_le_recenti() {
        let prova = disco_protocollo::azioni::Prova { percorso: r"C:\x\a.txt".into(), byte: 1, modificato: 0, impronta: None };
        for genere in [Genere::Installer, Genere::Doppioni, Genere::Sposta, Genere::Versioni] {
            let p = Proposta { chiave: "k".into(), genere, file: vec![prova.clone(), prova.clone()], tieni: None, nel_cloud: vec![], dove: None, byte: 2 };
            let testo = proposta(&p, &Scelta::default()).0.testo;
            let frase = format!("Contenuto diverso: decidi tu. Escluse le ultime {ORE_RECENTE} ore.");
            assert_eq!(testo == frase.as_str(), genere == Genere::Versioni, "{testo}");
        }
    }

    /// Un gruppo per ordine; senza ordine ognuna da sola; ciò che è vecchio va via, salvo ciò che è da controllare.
    #[test]
    fn gruppi_dei_fatti() {
        let vecchia = |id, stato| Azione { quando: ORA - FATTI - 1, ..azione(id, 0, "installer", "v.exe", stato) };
        let tutte = [
            azione(1, 5, "installer", "a.exe", StatoAzione::Fatta),
            azione(2, 5, "installer", "b.exe", StatoAzione::Fatta),
            azione(3, 0, "installer", "c.exe", StatoAzione::Fatta),
            azione(4, 0, "installer", "d.exe", StatoAzione::Fatta),
            azione(5, 6, "installer", "e.exe", StatoAzione::Toccata),
            vecchia(6, StatoAzione::Fatta),
            vecchia(7, StatoAzione::NonSiSa),
        ];
        let g = gruppi(&tutte, ORA);
        assert_eq!(g.iter().map(|g| (g.id.as_str(), g.azioni.len())).collect::<Vec<_>>(), [("a4", 1), ("a3", 1), ("a1", 2), ("a7", 1)]);
    }

    /// Un gruppo misto non si dice mai riuscito, e «Rimetti» conta solo ciò che si può rimettere.
    #[test]
    fn gruppo_misto_non_e_riuscito() {
        let titolo = |stati: &[StatoAzione], genere: &str| {
            let a: Vec<_> = stati.iter().enumerate().map(|(i, s)| azione(i as u64 + 1, 1, genere, "a.exe", *s)).collect();
            let g = gruppi(&a, ORA);
            let (d, _, p) = fatto(&g[0], |_| None, true, ORA, "");
            (d.titolo.to_string(), p.iter().find(|p| p.id == RIMETTI).map(|p| p.testo.to_string()).unwrap_or_default())
        };
        use StatoAzione::{Fatta, NonSiSa, Rifiutata, Rimessa};
        let no = Rifiutata(Motivo::InUso);
        for (stati, genere, frase, pulsante) in [
            (&[Fatta, Fatta][..], "installer", "2 installer nel Cestino", "Rimetti a posto"),
            (&[Fatta, no], "installer", "1 di 2 file nel Cestino", "Rimetti a posto 1 di 2"),
            (&[no, no], "installer", "2 file: non nel Cestino", ""),
            (&[no], "sposta", "1 file: non spostato", ""),
            (&[Fatta], "doppioni", "1 copia nel Cestino", "Rimetti a posto"),
            (&[Rimessa, Rimessa], "sposta", "2 file rimessi a posto", ""),
            (&[Fatta, NonSiSa], "installer", "1 file da controllare", "Rimetti a posto 1 di 2"),
            (&[Fatta, Rimessa], "installer", "1 di 2 file nel Cestino", "Rimetti a posto 1 di 2"),
        ] {
            assert_eq!(titolo(stati, genere), (frase.to_owned(), pulsante.to_owned()), "{stati:?}");
        }
        // Senza impronta non si sa che cosa c'è là: niente «Rimetti».
        let a = [Azione { impronta: String::new(), ..azione(1, 1, "installer", "a.exe", Fatta) }];
        assert!(da_rimettere(&gruppi(&a, ORA)[0]).is_empty());
    }

    /// Due voci fra cui scegliere non si leggono mai uguali.
    #[test]
    fn voci_da_scegliere_mai_uguali() {
        let due = [r"C:\a\uno\Foto\x.jpg", r"C:\b\uno\Foto\x.jpg", "C:\\b\\uno\\Foto\\x\u{200B}.jpg"];
        let t = luoghi_diversi(&due, true, "");
        assert_eq!(t.iter().collect::<HashSet<_>>().len(), 3, "{t:?}");
        assert!(t[2].contains("non si vedono"), "{t:?}");
        assert_eq!(luoghi_diversi(&due[..1], true, ""), ["C: › … › uno › Foto"]);
        // Due uguali fino in fondo si contano, e il numero non ne copia un'altra.
        assert_eq!(distingui(3, &[&|i| ["a", "a", "a (1)"][i].into()]), ["a (2)", "a (3)", "a (1)"]);
    }

    /// Sotto la cartella dell'utente si comincia da lì; fuori, sempre dal disco. Mai il nome dell'utente al posto di un luogo.
    #[test]
    fn luoghi_corti_e_senza_ambiguita() {
        let casa = r"C:\Utenti\prova";
        for (cartella, atteso) in [
            (r"C:\Utenti\prova\Download", "Download"),
            (r"c:\utenti\PROVA\Documenti\Manuali", "Documenti › Manuali"),
            (r"C:\Utenti\prova\a\b\c", "… › b › c"),
            (r"C:\Utenti\prova", "La tua cartella"),
            (r"C:\Utenti\prova2\Download", "C: › … › prova2 › Download"),
            (r"C:\Utenti", "C: › Utenti"),
            (r"D:\Download", "D: › Download"),
            (r"D:", "D:"),
            (r"\\nas\foto\mare", r"\\nas › foto › mare"),
        ] {
            assert_eq!(luogo(cartella, casa), atteso, "{cartella}");
        }
        assert_eq!(luogo(r"C:\Utenti\prova\Download", ""), "C: › … › prova › Download", "se non si sa quale sia");
    }

    /// Il taglio cercato a metà è quello più largo che ci sta.
    #[test]
    fn il_taglio_e_il_piu_largo() {
        for testo in ["Contratto molto lungo ".repeat(9) + ".pdf", "i".repeat(200), "Wil.".repeat(40), "a.".to_owned() + &"b".repeat(90)] {
            for massimo in [20.0, 61.0, 160.0, 300.0] {
                let t = nel_mezzo(&testo, Stile::NomeBloccante, massimo);
                assert!(larghezza(&t, Stile::NomeBloccante) <= massimo, "{t}");
                let largo = |c: char| larghezza(&c.to_string(), Stile::NomeBloccante);
                let piu_largo = testo.chars().map(largo).fold(0.0, f32::max);
                assert!(t == "…" || larghezza(&t, Stile::NomeBloccante) + piu_largo > massimo, "{massimo}: {t}");
            }
        }
    }

    #[test]
    fn debug_senza_nomi() {
        for (_, p) in crate::ponte::con_disco::tests::stati() {
            assert!(!format!("{p:?}").contains("prova"));
        }
    }
}
