//! La pagina Disco (I2, Task 8): che cosa si vede, tutto puro. Chi l'aggiorna e chi risponde è `ponte::con_disco`.
//!
//! I nomi passano da [`pulisci`] prima di arrivare a schermo, e si accorciano in mezzo: l'estensione resta sempre visibile, e il
//! testo intero lo dice il Narrator. Dall'interfaccia tornano solo le parole qui sotto, la chiave di una proposta e i numeri di
//! una riga o di una voce: mai un nome o un percorso.

use std::collections::HashSet;
use std::fmt;

use chrono::{DateTime, Local};
use slint::{Model, ModelRc, VecModel};

use super::disco::{com_e_andata, percorso_pulito, quali_file, IMPOSTA};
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
/// Una cartella protetta che non si trova: per ora tutte e due aprono le Impostazioni (Task 9).
pub const DOVE_E: &str = "disco.dove-e";
pub const NON_PIU: &str = "disco.non-piu";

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
    pub sospesa: bool,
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
            sospesa: false,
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
    se_cambia!(get_disco_sospesa, set_disco_sospesa, n.sospesa);
    if (&prima.chiave, prima.conferma) != (&n.dettaglio.chiave, n.dettaglio.conferma) {
        p.invoke_disco_nuovo(n.dettaglio.conferma);
    }
}

pub fn pulsante(id: &str, testo: &str, tipo: DiscoPulsanteTipo) -> DiscoPulsanteUi {
    DiscoPulsanteUi { id: id.into(), testo: testo.into(), tipo, ..Default::default() }
}

fn a_destra(p: DiscoPulsanteUi) -> DiscoPulsanteUi {
    DiscoPulsanteUi { a_destra: true, ..p }
}

use DiscoPulsanteTipo::{Bianco, Neutro, Rosa};

/// Una frase al centro, coi suoi pulsanti. `chiave`: quale frase è.
pub fn centro(chiave: &str, frase: &str, sotto: &str, pulsanti: Vec<DiscoPulsanteUi>) -> Pagina {
    Pagina {
        dettaglio: DiscoDettaglioUi { chiave: chiave.into(), titolo: frase.into(), testo: sotto.into(), barra: -1.0, ..Default::default() },
        pulsanti,
        ..Default::default()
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
    let barra = prima.filter(|p| *p > 0).map_or(-1.0, |p| (file as f32 / p as f32).min(0.98));
    let (id, testo) = if sospeso { (RIPRENDI, "Riprendi") } else { (PAUSA, "Pausa") };
    Pagina {
        vista: DiscoVistaUi::Corso,
        dettaglio: DiscoDettaglioUi {
            chiave: "corso".into(),
            titolo_intero: if sospeso { "Controllo sospeso" } else { "Controllo in corso" }.into(),
            testo: format!("{}. Legge soltanto: non sposta e non elimina niente.", if file == 1 { "file guardato" } else { "file guardati" }).into(),
            numero: migliaia(file).into(),
            barra,
            ..Default::default()
        },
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

/// Le impostazioni cambiate da fuori, tutte: si dice di sì solo a ciò che si legge.
pub fn scelta(chiave: &str, frase: &str, sotto: &str, cambiate: &[String], pulsanti: Vec<DiscoPulsanteUi>) -> Pagina {
    let mut p = centro(chiave, frase, sotto, pulsanti);
    if !cambiate.is_empty() {
        p.vista = DiscoVistaUi::Scelta;
        p.voci = cambiate.iter().map(|c| voce_testo(c, c)).collect();
    }
    p
}

/// La seconda conferma di «Ricomincia».
pub fn da_capo() -> Pagina {
    let mut p = centro(
        "da-capo",
        "Ricominciare da capo?",
        "Guarderò Download, Desktop, Documenti, Immagini e Video. Le cartelle escluse e quelle nel cloud segnate da te andranno aggiunte di nuovo. Di ciò che c'era tengo una copia.",
        vec![Default::default(), pulsante(ANNULLA, "Annulla", Neutro), pulsante(DA_CAPO_SI, "Ricomincia", Rosa)],
    );
    p.dettaglio.conferma = true;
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
    (1..c.len()).map(composto).find(|t| larghezza(t, stile) <= massimo).unwrap_or_else(|| "…".into())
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

/// Le ultime due cartelle: «Documenti › Fatture», «… › Documenti › Fatture».
fn luogo(cartella: &str) -> String {
    let intero = percorso_pulito(cartella);
    let parti: Vec<&str> = intero.split('\\').filter(|p| !p.is_empty()).collect();
    let ultime = &parti[parti.len().saturating_sub(2)..];
    let corte: Vec<String> = ultime.iter().map(|p| nel_mezzo(p, Stile::NomeBloccante, 170.0)).collect();
    format!("{}{}", if parti.len() > 2 { "… › " } else { "" }, corte.join(" › "))
}

/// Un testo diverso per ognuno: chi sceglie deve sapere quale. Prima la cartella, poi il percorso intero.
fn distinti(percorsi: &[String], cartelle: bool) -> Vec<String> {
    let corto = |p: &String| luogo(if cartelle { p } else { cartella_di(p) });
    let unici = |v: &[String]| v.iter().collect::<HashSet<_>>().len() == v.len();
    let mut testi: Vec<String> = percorsi.iter().map(corto).collect();
    if !unici(&testi) {
        testi = percorsi.iter().map(|p| percorso_pulito(p)).collect();
    }
    if !unici(&testi) {
        testi = testi.iter().enumerate().map(|(i, t)| format!("{t} ({})", i + 1)).collect();
    }
    testi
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

fn voce_file(p: &str, valore: String) -> DiscoVoceUi {
    let narratore = format!("{}, in {}, {valore}", nome_intero(p), percorso_pulito(cartella_di(p)));
    // Il valore è in mono da 12 px.
    let massimo = LARGO_VOCE - valore.chars().count() as f32 * 7.4;
    DiscoVoceUi { valore: valore.into(), ..voce_testo(&nome(p, massimo), narratore.trim_end_matches(", ")) }
}

// ─── Le proposte ─────────────────────────────────────────────────────────────────────────────────

/// Che cosa si vede di una proposta oltre a lei.
#[derive(Default, Clone, Copy)]
pub struct Scelta<'a> {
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

pub fn riga_proposta(i: usize, p: &Proposta) -> DiscoRigaUi {
    let n = p.file.len();
    let primo = p.file.first().map_or("", |f| f.percorso.as_str());
    let valore = quanto(p.byte);
    let citato = |prima: &str| {
        let resto = larghezza(&format!("{prima}«»{valore}"), Stile::NomeBloccante);
        format!("{prima}«{}»", nome(primo, LARGO_RIGA - resto))
    };
    let (icona, testo, narratore) = match p.genere {
        Genere::Installer if n == 1 => (DiscoIconaUi::Pacco, "1 installer già installato".into(), None),
        Genere::Installer => (DiscoIconaUi::Pacco, format!("{n} installer già installati"), None),
        Genere::Doppioni => (DiscoIconaUi::Copie, citato(&format!("{n} copie di ")), Some(format!("{n} copie di «{}»", nome_intero(primo)))),
        Genere::Versioni => (DiscoIconaUi::Strati, citato(&format!("{n} versioni di ")), Some(format!("{n} versioni di «{}»", nome_intero(primo)))),
        Genere::Sposta => (DiscoIconaUi::Documento, format!("{} in {}", file(n), nome(cartella_di(primo), 130.0)), None),
    };
    let detto = narratore.unwrap_or_else(|| testo.clone());
    DiscoRigaUi { id: format!("p{i}").into(), icona, nome: testo.into(), narratore: format!("{detto}, {valore}").into(), valore: valore.into() }
}

/// I file che un sì toglierebbe, e quanto pesano.
fn da_togliere(p: &Proposta, resta: Option<usize>) -> (Vec<usize>, u64) {
    let quali: Vec<usize> = (0..p.file.len()).filter(|i| !p.nel_cloud.contains(i) && Some(*i) != resta).collect();
    let byte = quali.iter().map(|i| p.file[*i].byte).sum();
    (quali, byte)
}

/// La cartella comune, se è una sola.
fn da(p: &Proposta) -> Option<&str> {
    let prima = cartella_di(&p.file.first()?.percorso);
    p.file.iter().all(|f| cartella_di(&f.percorso).eq_ignore_ascii_case(prima)).then_some(prima)
}

/// Il dettaglio di una proposta, le sue voci e i suoi pulsanti.
pub fn proposta(p: &Proposta, s: &Scelta<'_>) -> (DiscoDettaglioUi, Vec<DiscoVoceUi>, Vec<DiscoPulsanteUi>) {
    let n = p.file.len();
    let primo = p.file.first().map_or("", |f| f.percorso.as_str());
    let resta = if p.genere == Genere::Doppioni { s.tieni.or(p.tieni) } else { None };
    let (vanno, byte) = da_togliere(p, resta);
    let mut d = DiscoDettaglioUi { chiave: p.chiave.as_str().into(), barra: -1.0, ..Default::default() };
    if let Some(c) = da(p) {
        (d.da, d.da_intero) = (luogo(c).into(), percorso_pulito(c).into());
    }
    let no = || pulsante(NO, "No", Neutro);
    let tardi = || pulsante(TARDI, "Più tardi", Neutro);
    let elenco = |quali: &[usize]| quali.iter().map(|i| voce_file(&p.file[*i].percorso, quanto(p.file[*i].byte))).collect::<Vec<_>>();
    if s.conferma {
        d.conferma = true;
        d.titolo = format!("Mettere nel Cestino {}, {}?", file(vanno.len()), quanto(byte)).into();
        d.testo = "Finché restano nel Cestino puoi rimetterli a posto da «Fatto».".into();
        if let Some(r) = resta.and_then(|r| p.file.get(r)) {
            d.nota = format!("Resta «{}» in {}.", nome(&r.percorso, 240.0), luogo(cartella_di(&r.percorso))).into();
        }
        let voci = vanno.iter().map(|i| {
            let v = voce_file(&p.file[*i].percorso, quanto(p.file[*i].byte));
            // Le copie hanno spesso lo stesso nome: si dice da dove.
            if p.genere == Genere::Doppioni { DiscoVoceUi { testo: format!("{} — {}", v.testo, luogo(cartella_di(&p.file[*i].percorso))).into(), ..v } } else { v }
        });
        let pulsanti = vec![Default::default(), a_destra(pulsante(ANNULLA, "Annulla", Neutro)), a_destra(pulsante(CONFERMA, "Metti nel Cestino", Rosa))];
        return (d, voci.collect(), pulsanti);
    }
    match p.genere {
        Genere::Sposta => {
            let dove = s.altrove.map(|m| m.cartella.as_str()).or(p.dove.as_ref().map(|a| a.cartella.as_str())).unwrap_or_default();
            (d.a, d.a_intero) = (luogo(dove).into(), percorso_pulito(dove).into());
            let chi = |nome: String| if n == 1 { format!("«{nome}»") } else { file(n) };
            d.titolo = format!("Sposta {} in {}", chi(nome(primo, LARGO_TITOLO - 260.0)), nome(dove, 170.0)).into();
            d.titolo_intero = format!("Sposta {} in {}", chi(nome_intero(primo)), nome_intero(dove)).into();
            let date = p.file.iter().map(|f| f.modificato);
            let (prima, ultima) = (data(date.clone().min().unwrap_or_default()), data(date.max().unwrap_or_default()));
            d.testo = if prima == ultima { format!("Data di modifica: {prima}.") } else { format!("Modificati fra il {prima} e il {ultima}.") }.into();
            d.nota = "Resta sullo stesso disco: ordina, non libera spazio.".into();
            let mut voci = elenco(&vanno);
            if s.cambia {
                let di_serie = p.dove.iter().map(|a| a.cartella.clone());
                let tutte: Vec<String> = di_serie.chain(s.mete.iter().map(|m| m.cartella.clone())).collect();
                let scelta = s.altrove.and_then(|m| s.mete.iter().position(|x| x == m)).map_or(0, |i| i + 1);
                let testi = distinti(&tutte, true);
                voci = tutte
                    .iter()
                    .zip(testi)
                    .enumerate()
                    .map(|(i, (c, testo))| DiscoVoceUi {
                        id: format!("m{i}").into(),
                        tipo: DiscoVoceTipo::Scelta,
                        testo: testo.into(),
                        scelta: i == scelta,
                        narratore: percorso_pulito(c).into(),
                        ..Default::default()
                    })
                    .collect();
                (d.sceglibili, d.voce_scelta) = (voci.len() as i32, scelta as i32);
                // Dove va lo dice già la cartella scelta: il posto serve alle altre.
                (d.testo, d.nota, d.a, d.a_intero) = Default::default();
            }
            let mut pulsanti = vec![pulsante(SI, "Sì, sposta", Bianco), no(), tardi()];
            if !s.mete.is_empty() && !s.cambia {
                pulsanti.push(DiscoPulsanteUi { narratore: "Cambia la cartella d'arrivo".into(), ..a_destra(pulsante(CAMBIA, "Cambia", Neutro)) });
            }
            (d, voci, pulsanti)
        }
        Genere::Installer => {
            d.titolo = format!("Metti nel Cestino {}", if n == 1 { "1 installer".into() } else { format!("{n} installer") }).into();
            d.testo = if n == 1 { "Il programma è già installato, alla stessa versione o a una più nuova." } else { "I programmi sono già installati, alla stessa versione o a una più nuova." }.into();
            d.nota = format!("{}, liberi quando svuoti il Cestino.", quanto(byte)).into();
            (d, elenco(&vanno), vec![pulsante(SI, "Sì, nel Cestino", Bianco), no(), tardi(), a_destra(pulsante(VEDI, "Vedi i file", Neutro))])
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
            let percorsi: Vec<String> = p.file.iter().map(|f| f.percorso.clone()).collect();
            let testi = distinti(&percorsi, false);
            let voce = |i: usize| {
                let (f, nube) = (&p.file[i], p.nel_cloud.contains(&i));
                let intero = percorso_pulito(&f.percorso);
                DiscoVoceUi {
                    id: format!("c{i}").into(),
                    tipo: if nube { DiscoVoceTipo::Nube } else { DiscoVoceTipo::Scelta },
                    testo: testi[i].as_str().into(),
                    valore: if nube { "resta lì".into() } else { data(f.modificato).into() },
                    scelta: Some(i) == resta,
                    narratore: if nube { format!("{intero}, nel cloud o non si sa: resta lì, isola non la tocca") } else { format!("Tieni {intero}, modificato il {}", data(f.modificato)) }.into(),
                }
            };
            let (libere, nube): (Vec<usize>, Vec<usize>) = (0..n).partition(|i| !p.nel_cloud.contains(i));
            d.sceglibili = libere.len() as i32;
            d.voce_scelta = libere.iter().position(|i| Some(*i) == resta).unwrap_or(0) as i32;
            let voci = libere.into_iter().chain(nube).map(voce).collect();
            let mut pulsanti = if resta.is_some() && !vanno.is_empty() { vec![pulsante(SI, "Sì, tieni questa", Bianco)] } else { Vec::new() };
            pulsanti.extend([no(), tardi()]);
            (d, voci, pulsanti)
        }
        Genere::Versioni => {
            let titolo = |nome: String| format!("{n} versioni di «{nome}»");
            (d.titolo, d.titolo_intero) = (titolo(nome(primo, LARGO_TITOLO - 160.0)).into(), titolo(nome_intero(primo)).into());
            d.testo = "Contenuto diverso: decidi tu.".into();
            // Le cartelle le dicono le voci, a chi ascolta: qui servono i tre nomi.
            (d.da, d.da_intero) = Default::default();
            let voci = p.file.iter().map(|f| voce_file(&f.percorso, format!("{} · {}", data(f.modificato), quanto(f.byte)))).collect();
            (d, voci, vec![pulsante(VEDI, "Apri la cartella", Neutro), pulsante(NO, "Va bene così", Neutro), tardi()])
        }
    }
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

/// Il file da far vedere in Esplora file, se non è nel Cestino.
pub fn da_vedere(g: &Gruppo<'_>) -> Option<String> {
    g.azioni.iter().find_map(|a| match (&a.ora_in, a.stato) {
        (Some(p), _) if !nel_cestino(p) => Some(p.clone()),
        (None, StatoAzione::Rimessa) => Some(a.da.clone()),
        _ => None,
    })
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

pub fn riga_fatto(g: &Gruppo<'_>, adesso: i64) -> DiscoRigaUi {
    let nome = titolo_gruppo(g);
    let quando = giorno(g.azioni.iter().map(|a| a.quando).max().unwrap_or_default(), adesso);
    let icona = match g.azioni[0].genere {
        _ if g.azioni.iter().all(|a| a.stato == StatoAzione::Rimessa) => DiscoIconaUi::Cartella,
        GenereAzione::Sposta => DiscoIconaUi::Documento,
        GenereAzione::Installer | GenereAzione::Doppioni => DiscoIconaUi::Cestino,
    };
    DiscoRigaUi { id: g.id.as_str().into(), icona, narratore: format!("{nome}, {quando}").into(), nome: nome.into(), valore: quando.into() }
}

/// Il dettaglio di un gruppo. `frase`: com'è andata l'azione col numero, se lo si è appena saputo. `rimetti`: falso se lo si sta
/// già facendo.
pub fn fatto(g: &Gruppo<'_>, frase: impl Fn(u64) -> Option<String>, rimetti: bool, adesso: i64) -> (DiscoDettaglioUi, Vec<DiscoVoceUi>, Vec<DiscoPulsanteUi>) {
    let n = g.azioni.len();
    let ora = g.azioni.iter().map(|a| a.quando).max().unwrap_or_default();
    let byte = g.azioni.iter().map(|a| a.byte).sum();
    let mut d = DiscoDettaglioUi {
        chiave: g.id.as_str().into(),
        titolo: titolo_gruppo(g).into(),
        testo: format!("{}, con il tuo sì. {}.", maiuscola(&quando(ora, adesso)), quanto(byte)).into(),
        barra: -1.0,
        ..Default::default()
    };
    let prima = cartella_di(&g.azioni[0].da);
    if g.azioni.iter().all(|a| cartella_di(&a.da).eq_ignore_ascii_case(prima)) {
        (d.da, d.da_intero) = (luogo(prima).into(), percorso_pulito(prima).into());
    }
    // Per primo ciò che la persona deve andare a vedere, poi ciò che non è riuscito.
    let mut ordinate = g.azioni.clone();
    ordinate.sort_by_key(|a| (!da_controllare(a), !matches!(a.stato, StatoAzione::Rifiutata(_))));
    let voci = ordinate
        .iter()
        .map(|a| {
            let com_e = frase(a.id).or_else(|| com_e_andata(a, None)).unwrap_or_default();
            voce_testo(&format!("{}: {com_e}", nome(&a.da, 300.0)), &format!("{}: {com_e}", nome_intero(&a.da)))
        })
        .collect();
    let si_rimettono = da_rimettere(g).len();
    if g.azioni.iter().any(|a| a.stato == StatoAzione::Fatta && a.ora_in.as_deref().is_some_and(nel_cestino)) {
        d.nota = "Finché non svuoti il Cestino puoi rimetterli a posto.".into();
    }
    let mut pulsanti = Vec::new();
    if rimetti && si_rimettono > 0 {
        let testo = if si_rimettono == n { "Rimetti a posto".into() } else { format!("Rimetti a posto {si_rimettono} di {n}") };
        pulsanti.push(pulsante(RIMETTI, &testo, Neutro));
    }
    if da_vedere(g).is_some() {
        pulsanti.push(pulsante(VEDI, "Vedi i file", Neutro));
    }
    (d, voci, pulsanti)
}

/// Ciò che non è nemmeno partito: nel registro non c'è.
pub fn riga_non_fatto(i: usize, nome: &str) -> DiscoRigaUi {
    let testo = format!("Non fatto: {}", nel_mezzo(nome, Stile::NomeBloccante, 170.0));
    DiscoRigaUi { id: format!("n{i}").into(), icona: DiscoIconaUi::Documento, narratore: format!("Non fatto: {nome}").into(), nome: testo.into(), valore: Default::default() }
}

pub fn non_fatto(i: usize, nome: &str, frase: &str) -> DiscoDettaglioUi {
    let titolo = quali_file(&[nome.to_owned()]);
    DiscoDettaglioUi { chiave: format!("n{i}").into(), titolo: "Non fatto".into(), titolo_intero: format!("Non fatto: {titolo}").into(), testo: titolo.into(), nota: frase.into(), barra: -1.0, ..Default::default() }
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
        let mut testi = format!("{:?}{:?}", riga_fatto(&g, ORA), fatto(&g, |_| None, true, ORA));
        let prova = disco_protocollo::azioni::Prova { percorso: male.into(), byte: 1, modificato: 0, impronta: None };
        let arrivo = Arrivo { destinazione: "a".into(), cartella: male.into() };
        for genere in [Genere::Installer, Genere::Doppioni, Genere::Sposta, Genere::Versioni] {
            let p = Proposta { chiave: "k".into(), genere, file: vec![prova.clone(), prova.clone()], tieni: Some(0), nel_cloud: vec![], dove: Some(arrivo.clone()), byte: 2 };
            for (conferma, cambia) in [(false, false), (true, false), (false, true)] {
                testi += &format!("{:?}", proposta(&p, &Scelta { mete: std::slice::from_ref(&arrivo), conferma, cambia, ..Default::default() }));
            }
            testi += &format!("{:?}", riga_proposta(0, &p));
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
            let (d, _, p) = fatto(&g[0], |_| None, true, ORA);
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
        let due = [r"C:\a\uno\Foto\x.jpg".to_owned(), r"C:\b\uno\Foto\x.jpg".to_owned(), "C:\\b\\uno\\Foto\\x\u{200B}.jpg".to_owned()];
        let t = distinti(&due, false);
        assert_eq!(t.iter().collect::<HashSet<_>>().len(), 3, "{t:?}");
        assert_eq!(distinti(&due[..1], false), ["… › uno › Foto"]);
    }

    #[test]
    fn debug_senza_nomi() {
        for (_, p) in crate::ponte::con_disco::tests::stati() {
            assert!(!format!("{p:?}").contains("prova"));
        }
    }
}
