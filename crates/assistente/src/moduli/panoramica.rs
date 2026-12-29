//! La barra delle schede della cornice (ridisegno F1, Task 6): dove sta ogni scheda e come la
//! legge Narrator. Funzioni pure: le scrive nel pannello `Ponte::scrivi_schede`.
//!
//! La Panoramica a griglia (Task 8): i bersagli del fuoco da tastiera sono numeri fissi (le
//! stesse costanti stanno in `ui/guscio/panoramica.slint`, un test le confronta) e l'ordine di Tab
//! lo decide `ordine_tab` da ciò che c'è adesso (`Composizione`). Oltre 8 moduli la Griglia va a
//! pagine (F6): `pagine` e `carte_della_pagina` le contano, `naviga` dice dove portano le frecce e
//! PagSu/PagGiù. Gli id dei bersagli restano assoluti (la carta 8 è 16 anche a pagina 2).
//!
//! L'Orologio (Task 9) usa gli stessi posti e lo stesso ordine: la modalità (`ModoPanoramica`) e
//! il testo della fascia (`fascia`) sono qui. Oltre 4 moduli (G0.3) `dividi_orologio` decide chi ha
//! la tessera e chi va nei compatti della fascia, con «+N» e «Tutte le app».

use super::misura::{larghezza, Stile};
use super::registro::Registro;
use super::Tono;
use crate::attenzione::Livello;
use std::ops::Range;

/// La voce che ti aspetta: «Nega» (il primo pulsante non delicato), l'altro pulsante («Consenti»
/// o «Apri») e «+N in attesa ›».
pub const ID_NEGA: i32 = 100;
pub const ID_CONSENTI: i32 = 101;
pub const ID_ALTRE: i32 = 102;
/// Le schede della barra: `ID_SCHEDA + k`.
pub const ID_SCHEDA: i32 = 200;
pub const ID_RICERCA: i32 = 300;
pub const ID_VOLUME: i32 = 310;
pub const ID_MENU: i32 = 320;
/// «N in attesa ›» della riga alta (Griglia) o «{n} avvisi ›» della fascia (Orologio).
pub const ID_IN_ATTESA: i32 = 330;
/// «Non disturbare ×» della riga alta (c'è solo se l'ha acceso l'interruttore: si spegne da qui).
pub const ID_NON_DISTURBARE: i32 = 340;
/// I posti delle carte di una pagina: la carta del modulo k è `2k`, il suo bottone d'azione
/// `2k + 1` (pagina 0: 0…15, pagina 1: 16…31). Le carte stanno 4 per riga (`PER_RIGA`), in una o
/// due righe (`righe`).
pub const POSTI: usize = 8;
pub const PER_RIGA: usize = 4;
/// I compatti della fascia dell'Orologio (G0.3): il compatto i è `ID_COMPATTO + i` (i da 0 a
/// `COMPATTI - 1`), «Tutte le app» è `ID_TUTTE`.
pub const ID_COMPATTO: i32 = 350;
pub const ID_TUTTE: i32 = 360;
/// «in prestito» sulla quarta tessera (F6): il pulsante del suo menu.
pub const PRESTITO: i32 = 370;
/// I posti fissi dei compatti nella fascia (spec §5.5).
pub const COMPATTI: usize = 3;

/// Ciò che la Panoramica mostra adesso, per l'ordine di Tab: la voce che ti aspetta (coi suoi
/// pulsanti), il suo «+N», «Non disturbare ×» e «N in attesa ›» della riga alta, quali carte hanno l'azione, quante
/// schede ha la barra e se c'è il volume.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Composizione {
    pub voce: bool,
    /// La voce ha un pulsante solo: manca «Nega», o manca l'altro («Consenti» o «Apri»).
    pub senza_nega: bool,
    pub senza_altro: bool,
    pub altre: bool,
    pub in_attesa: bool,
    pub non_disturbare: bool,
    pub azioni: Vec<bool>,
    pub schede: usize,
    pub volume: bool,
    /// Solo nell'Orologio (G0.3): le tessere, come indici in `azioni` nell'ordine dei posti
    /// (`None`: la Griglia, dove le carte sono quelle della pagina).
    pub tessere: Option<Vec<usize>>,
    /// Il modulo della quarta tessera in prestito (F6): dopo di lei viene il suo pulsante.
    pub ospite: Option<usize>,
    /// Quanti compatti mostra la fascia (al più `COMPATTI`) e se c'è «Tutte le app».
    pub compatti: usize,
    pub tutte: bool,
    /// La pagina mostrata dalla Griglia, da 0 (l'Orologio la ignora).
    pub pagina: usize,
}

/// L'ordine di Tab della Panoramica, coi soli bersagli che ci sono adesso: voce («Nega» → «Consenti» → «+N»), «Non disturbare ×» (se c'è,
/// prima di «N in attesa ›» come nella riga alta), «N in attesa ›» (spec
/// §5.9, C11: la riga alta in cima, prima delle carte), carte (corpo → azione, solo se c'è),
/// schede, ricerca, volume (se c'è), «⋯». Nella Griglia ci sono le sole carte della pagina; quelle
/// coperte dalla voce (`coperta`: la prima riga con 5+ moduli) non sono tappe finché la voce si
/// vede. Nell'Orologio (G0.3) le carte sono le
/// tessere (dopo l'ospite, se c'è, il suo «in prestito»), e dopo di loro vengono i compatti e «Tutte le app».
pub fn ordine_tab(c: &Composizione) -> Vec<i32> {
    let mut ordine = Vec::new();
    if c.voce {
        if !c.senza_nega {
            ordine.push(ID_NEGA);
        }
        if !c.senza_altro {
            ordine.push(ID_CONSENTI);
        }
        if c.altre {
            ordine.push(ID_ALTRE);
        }
    }
    if c.non_disturbare {
        ordine.push(ID_NON_DISTURBARE);
    }
    if c.in_attesa {
        ordine.push(ID_IN_ATTESA);
    }
    // Le carte: nella Griglia quelle della pagina meno le coperte, nell'Orologio le tessere (la
    // voce non ne copre nessuna).
    let carte: Vec<usize> = match &c.tessere {
        None => raggiungibili(c, c.pagina),
        Some(tessere) => tessere_presenti(c, tessere).collect(),
    };
    for k in carte {
        let azione = c.azioni[k];
        let k = k as i32;
        ordine.push(2 * k);
        if azione {
            ordine.push(2 * k + 1);
        }
        if c.ospite.is_some_and(|o| o as i32 == k) {
            ordine.push(PRESTITO);
        }
    }
    // G0.3: dopo le tessere i compatti della fascia e «Tutte le app» (spec §5.9).
    ordine.extend((0..c.compatti.min(COMPATTI) as i32).map(|i| ID_COMPATTO + i));
    if c.tutte {
        ordine.push(ID_TUTTE);
    }
    ordine.extend((0..c.schede as i32).map(|k| ID_SCHEDA + k));
    ordine.push(ID_RICERCA);
    if c.volume {
        ordine.push(ID_VOLUME);
    }
    ordine.push(ID_MENU);
    ordine
}

/// Le righe di carte della Griglia (spec §5.5): una fino a `PER_RIGA` moduli (sopra c'è
/// l'orologio grande), poi due (l'ora va piccola nella riga alta).
pub fn righe(moduli: usize) -> usize {
    if moduli > PER_RIGA {
        2
    } else {
        1
    }
}

/// Le pagine della Griglia: `POSTI` moduli l'una, almeno una.
pub fn pagine(moduli: usize) -> usize {
    moduli.div_ceil(POSTI).max(1)
}

/// I moduli della pagina (da 0; oltre l'ultima vale l'ultima).
pub fn carte_della_pagina(pagina: usize, moduli: usize) -> Range<usize> {
    let inizio = pagina.min(pagine(moduli) - 1) * POSTI;
    inizio..(inizio + POSTI).min(moduli)
}

/// Le carte della pagina che la voce non copre.
fn raggiungibili(c: &Composizione, pagina: usize) -> Vec<usize> {
    let moduli = c.azioni.len();
    carte_della_pagina(pagina, moduli).filter(|&k| !coperta(k, moduli, c.voce)).collect()
}

/// Le tessere dell'Orologio che corrispondono a un modulo, al più `PER_RIGA`.
fn tessere_presenti<'a>(c: &'a Composizione, tessere: &'a [usize]) -> impl Iterator<Item = usize> + 'a {
    tessere.iter().copied().filter(|&k| k < c.azioni.len()).take(PER_RIGA)
}

/// La carta k è coperta dalla voce che ti aspetta (spec §5.5): con 5+ moduli la voce sta sulla
/// prima riga di ogni pagina, alta come una carta, finché non rispondi. Coperta, la carta dice
/// «Aspetta» e non è una tappa di Tab; nessuna carta si sposta. Con al più 4 moduli la voce sta al
/// posto dell'orologio e non copre nulla.
pub fn coperta(k: usize, moduli: usize, voce: bool) -> bool {
    voce && righe(moduli) == 2 && k % POSTI < PER_RIGA
}

/// Il bersaglio dopo (o prima) di `attuale`, in giro; un `attuale` che non è nell'elenco (nessun
/// fuoco, bersaglio sparito): il primo andando avanti, l'ultimo tornando indietro.
pub fn prossimo(ordine: &[i32], attuale: i32, avanti: bool) -> i32 {
    let n = ordine.len();
    if n == 0 {
        return attuale;
    }
    match ordine.iter().position(|&id| id == attuale) {
        Some(i) if avanti => ordine[(i + 1) % n],
        Some(i) => ordine[(i + n - 1) % n],
        None if avanti => ordine[0],
        None => ordine[n - 1],
    }
}

/// I gesti che muovono il fuoco fra le carte. Gli indici (0…5, in quest'ordine) sono quelli che
/// passa Slint.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Gesto {
    Destra,
    Sinistra,
    Su,
    Giu,
    PaginaSu,
    PaginaGiu,
}

impl Gesto {
    pub fn da_indice(i: i32) -> Option<Gesto> {
        use Gesto::*;
        [Destra, Sinistra, Su, Giu, PaginaSu, PaginaGiu].get(usize::try_from(i).ok()?).copied()
    }
}

/// Dove porta un gesto: la pagina da mostrare e il bersaglio. `fuoco` −1: sceglie il pannello (la
/// voce, o nessuna carta raggiungibile).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Salto {
    pub pagina: usize,
    pub fuoco: i32,
}

/// I bersagli che le frecce toccano: la voce (coi suoi pulsanti) e le carte.
fn voce_o_carta(id: i32) -> bool {
    (0..=ID_ALTRE).contains(&id)
}

/// Il corpo della carta k (`None`: nessuna carta, −1).
fn corpo(k: Option<usize>) -> i32 {
    k.map_or(-1, |k| 2 * k as i32)
}

/// Il posto nella pagina (0…7) della carta che ha il fuoco; `None`: il fuoco non è su una sua carta.
fn posto_del_fuoco(attuale: i32, carte: &Range<usize>) -> Option<usize> {
    if !(0..ID_NEGA).contains(&attuale) {
        return None;
    }
    let k = attuale as usize / 2;
    carte.contains(&k).then(|| k - carte.start)
}

/// Dove va il fuoco per un gesto; `None`: il gesto non fa niente. Non porta mai su «Consenti» se
/// non con ←/→ dal bersaglio accanto (permessi M3).
///
/// Nella Griglia ←/→ scorrono voce e carte della pagina e ai due capi la voltano, ↑/↓ cambiano
/// riga, PagSu/PagGiù voltano tenendo il posto. Nell'Orologio le frecce non hanno pagine.
pub fn naviga(c: &Composizione, attuale: i32, gesto: Gesto) -> Option<Salto> {
    match &c.tessere {
        None => naviga_griglia(c, attuale, gesto),
        Some(tessere) => naviga_orologio(c, tessere, attuale, gesto),
    }
}

/// ←/→ com'è sempre stato: la tappa di Tab accanto, solo se è della voce o una carta.
fn accanto(c: &Composizione, attuale: i32, avanti: bool) -> Option<i32> {
    Some(prossimo(&ordine_tab(c), attuale, avanti)).filter(|&id| voce_o_carta(id))
}

fn naviga_orologio(c: &Composizione, tessere: &[usize], attuale: i32, gesto: Gesto) -> Option<Salto> {
    let fuoco = match gesto {
        Gesto::Destra | Gesto::Sinistra => accanto(c, attuale, gesto == Gesto::Destra)?,
        // ↑ dalle tessere alla voce: il suo bersaglio lo sceglie il pannello.
        Gesto::Su if c.voce && (attuale < ID_NEGA || attuale == PRESTITO) => -1,
        // «in prestito» sta in cima alla sua tessera.
        Gesto::Giu if attuale == PRESTITO => corpo(c.ospite),
        Gesto::Giu if !(0..ID_NEGA).contains(&attuale) => corpo(Some(tessere_presenti(c, tessere).next()?)),
        _ => return None,
    };
    Some(Salto { pagina: 0, fuoco })
}

fn naviga_griglia(c: &Composizione, attuale: i32, gesto: Gesto) -> Option<Salto> {
    let moduli = c.azioni.len();
    let pagina = c.pagina.min(pagine(moduli) - 1);
    let carte = carte_della_pagina(pagina, moduli);
    let posto = posto_del_fuoco(attuale, &carte);
    let resta = |fuoco| Some(Salto { pagina, fuoco });
    // La pagina accanto; `None` ai due capi.
    let volta = |avanti: bool| {
        if avanti {
            Some(pagina + 1).filter(|&p| p < pagine(moduli))
        } else {
            pagina.checked_sub(1)
        }
    };
    match gesto {
        Gesto::Destra | Gesto::Sinistra => {
            let avanti = gesto == Gesto::Destra;
            if let Some(id) = accanto(c, attuale, avanti) {
                return resta(id);
            }
            // La pagina si volta solo dall'ultimo (→) o dal primo (←) fra voce e carte; ← anche
            // dalla prima carta, che con la voce ha «N in attesa ›» fra sé e lei.
            let mut bersagli = ordine_tab(c).into_iter().filter(|&id| voce_o_carta(id));
            let capo = if avanti { bersagli.next_back() } else { bersagli.next() };
            let prima_carta = !avanti && raggiungibili(c, pagina).first().is_some_and(|&k| attuale == corpo(Some(k)));
            if capo != Some(attuale) && !prima_carta {
                return None;
            }
            let pagina = volta(avanti)?;
            let carte = raggiungibili(c, pagina);
            let k = if avanti { carte.first() } else { carte.last() };
            Some(Salto { pagina, fuoco: corpo(k.copied()) })
        }
        Gesto::Su => match posto {
            Some(i) if i >= PER_RIGA => {
                let k = carte.start + i - PER_RIGA;
                resta(corpo(Some(k).filter(|&k| !coperta(k, moduli, c.voce))))
            }
            _ if c.voce && attuale < ID_NEGA => resta(-1),
            _ => None,
        },
        Gesto::Giu => match posto {
            // La stessa colonna della seconda riga, o l'ultima carta.
            Some(i) if i < PER_RIGA && carte.len() > PER_RIGA => {
                resta(corpo(Some(carte.start + (i + PER_RIGA).min(carte.len() - 1))))
            }
            Some(_) => None,
            None => resta(corpo(Some(*raggiungibili(c, pagina).first()?))),
        },
        Gesto::PaginaSu | Gesto::PaginaGiu => {
            let nuova = volta(gesto == Gesto::PaginaGiu)?;
            let Some(i) = posto else {
                return Some(Salto { pagina: nuova, fuoco: attuale });
            };
            let carte = carte_della_pagina(nuova, moduli);
            let mut i = i.min(carte.len() - 1);
            if coperta(carte.start + i, moduli, c.voce) {
                if carte.len() <= PER_RIGA {
                    return Some(Salto { pagina: nuova, fuoco: -1 });
                }
                i = (PER_RIGA + i).min(carte.len() - 1);
            }
            Some(Salto { pagina: nuova, fuoco: corpo(Some(carte.start + i)) })
        }
    }
}

/// Il contatore delle voci in attesa della riga alta e della fascia dell'Orologio (Giro grafico,
/// Task 11a, 3A): dice il livello più alto che c'è, nella sua parola e nel suo colore («1 ti
/// aspetta ›», «2 da guardare ›», «5 avvisi ›»); la freccia è un'icona. `nome` è il testo per
/// Narrator, con tutti i livelli: «In attesa: 1 ti aspetta, 4 quando vuoi».
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Contatore {
    pub testo: String,
    pub nome: String,
    pub livello: Livello,
}

/// Il contatore per i conteggi di `coda::conteggi` (totale, ti aspetta, da guardare, quando vuoi);
/// `None` senza voci.
pub fn contatore(conteggi: [usize; 4]) -> Option<Contatore> {
    let [_, aspettano, da_guardare, informazioni] = conteggi;
    let (testo, livello) = if aspettano > 0 {
        (if aspettano == 1 { "1 ti aspetta".to_owned() } else { format!("{aspettano} ti aspettano") }, Livello::Bloccante)
    } else if da_guardare > 0 {
        (format!("{da_guardare} da guardare"), Livello::Attenzione)
    } else if informazioni > 0 {
        (if informazioni == 1 { "1 avviso".to_owned() } else { format!("{informazioni} avvisi") }, Livello::Informazione)
    } else {
        return None;
    };
    let parti: Vec<String> = [
        (aspettano, if aspettano == 1 { "ti aspetta" } else { "ti aspettano" }),
        (da_guardare, "da guardare"),
        (informazioni, "quando vuoi"),
    ]
    .into_iter()
    .filter(|(n, _)| *n > 0)
    .map(|(n, parola)| format!("{n} {parola}"))
    .collect();
    Some(Contatore { testo, nome: format!("In attesa: {}", parti.join(", ")), livello })
}

/// Le due modalità della Panoramica (spec §5.5), scelte in Impostazioni › Isola › Panoramica e
/// salvate in `Config.panoramica`. Predefinita Griglia (decisione di Paolo, 20/11).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ModoPanoramica {
    #[default]
    Griglia,
    Orologio,
}

impl ModoPanoramica {
    /// Dalla configurazione: solo «orologio» è l'Orologio; vuoto, «griglia» e ogni altro valore
    /// (un file scritto a mano, il «quadranti» di prima) sono la Griglia.
    pub fn da_config(s: &str) -> ModoPanoramica {
        if s == "orologio" {
            ModoPanoramica::Orologio
        } else {
            ModoPanoramica::Griglia
        }
    }

    /// Il valore da salvare.
    pub fn come_str(self) -> &'static str {
        match self {
            ModoPanoramica::Griglia => "griglia",
            ModoPanoramica::Orologio => "orologio",
        }
    }

    /// L'indice della scelta (Impostazioni) e di `Pannello.panoramica`: 0 Griglia, 1 Orologio.
    pub fn indice(self) -> i32 {
        match self {
            ModoPanoramica::Griglia => 0,
            ModoPanoramica::Orologio => 1,
        }
    }

    /// Dall'indice della scelta; uno sconosciuto è la Griglia.
    pub fn da_indice(i: i32) -> ModoPanoramica {
        if i == 1 {
            ModoPanoramica::Orologio
        } else {
            ModoPanoramica::Griglia
        }
    }
}

/// La fascia «parlata» dell'Orologio (spec §5.5): `testo` si legge e basta, `avvisi` è il
/// bersaglio «{n} avvisi ›» che apre la Coda (vuoto se non ce ne sono; la freccia è un'icona,
/// §13.10), `nome` è il testo per Narrator.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Fascia {
    pub testo: String,
    pub avvisi: String,
    pub nome: String,
}

impl Fascia {
    /// Come si vede, con la freccia scritta come «›» (solo per i test e i messaggi).
    #[cfg(test)]
    pub fn come_si_legge(&self) -> String {
        if self.avvisi.is_empty() {
            self.testo.clone()
        } else {
            format!("{} · {} ›", self.testo, self.avvisi)
        }
    }
}

/// La fascia per regola, non per frasi (07 §3.1.2): `avvisi` sono le voci in attesa che la
/// Panoramica non mostra già (il contatore di `contatore`), `in_attesa_di_dati` i moduli che non
/// hanno ancora dato il primo riassunto (al primo avvio). Con la voce che ti aspetta la fascia
/// tace: la scelta la fa il pannello, che la nasconde.
pub fn fascia(avvisi: Option<&Contatore>, in_attesa_di_dati: usize) -> Fascia {
    let (testo, nome) = match in_attesa_di_dati {
        0 => ("Niente ti aspetta".to_owned(), "Niente ti aspetta".to_owned()),
        n => {
            let moduli = if n == 1 { "1 modulo".to_owned() } else { format!("{n} moduli") };
            (format!("Avvio in corso · {moduli} in attesa di dati"), format!("Avvio in corso, {moduli} in attesa di dati"))
        }
    };
    let avvisi = avvisi.map_or_else(String::new, |c| c.testo.clone());
    Fascia { testo, avvisi, nome }
}

/// Un compatto della fascia dell'Orologio (spec §5.5, G0.3): un modulo che non ha la tessera ma
/// ha qualcosa da dire. `valore` è la parola del tono (D3, `Tono::parola`); `narratore` il nome
/// per Narrator, composto qui («Prova 5, al lavoro, modulo 5 di 6»).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Compatto {
    pub id: &'static str,
    pub nome_breve: String,
    pub valore: String,
    pub tono: Tono,
    pub narratore: String,
}

/// Come l'Orologio divide i moduli: le tessere (gli id, nell'ordine dei posti), i compatti (al
/// più `COMPATTI`), quanti altri moduli hanno qualcosa da dire ma non ci stanno («+N»), se c'è
/// «Tutte le app» (più moduli dei posti delle tessere) e il modulo della tessera in prestito (la sua
/// posizione nell'ordine).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DivisioneOrologio {
    pub tessere: Vec<&'static str>,
    pub compatti: Vec<Compatto>,
    pub altri: usize,
    pub tutte: bool,
    pub ospite: Option<usize>,
}

/// Il prestito della quarta tessera (F6): `ospite` ha qualcosa da guardare e non ha una tessera, `cede` è il
/// quarto fissato, calmo, che gli lascia il posto.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Prestito {
    pub ospite: &'static str,
    pub cede: &'static str,
}

/// Il valore del compatto di chi ha ceduto il posto e non ha altro da dire.
const TORNA: &str = "tornerà qui";

/// Le tessere senza prestito: i primi 4 fissati nell'ordine.
fn fissate(registro: &Registro) -> Vec<&'static str> {
    registro.ordine_id().into_iter().filter(|id| registro.fissato(id)).take(PER_RIGA).collect()
}

/// Un prestito in corso ha ancora il suo posto: chi ha ceduto è il quarto fissato e l'ospite c'è, senza una
/// tessera sua. I toni non contano.
pub(super) fn prestito_al_suo_posto(registro: &Registro, p: Prestito) -> bool {
    let tessere = fissate(registro);
    tessere.get(PER_RIGA - 1) == Some(&p.cede) && !tessere.contains(&p.ospite) && registro.identita(p.ospite).is_some()
}

/// Chi prende in prestito la quarta tessera, all'apertura del pannello (F6). Il quarto fissato la cede solo da
/// calmo o vuoto (D10). La prende un modulo senza tessera che ha da guardare, che non è già nella voce
/// mostrata e che non è già stato visto: l'ospite di adesso finché vale, se no il più urgente (a parità, il
/// primo nell'ordine).
pub fn decidi_prestito(registro: &Registro) -> Option<Prestito> {
    let tessere = fissate(registro);
    let cede = *tessere.get(PER_RIGA - 1)?;
    if !matches!(registro.tono_effettivo(cede), Tono::Calmo | Tono::Vuoto) {
        return None;
    }
    let puo = |id: &&'static str| {
        !tessere.contains(id) && registro.da_guardare(id) && !registro.gia_visto(id) && registro.modulo_voce() != Some(*id)
    };
    let di_adesso = registro.prestito().map(|p| p.ospite).filter(puo);
    // `max_by_key` tiene l'ultimo a parità: all'indietro è il primo nell'ordine.
    let ospite = di_adesso.or_else(|| {
        registro.ordine_id().into_iter().filter(puo).rev().max_by_key(|id| registro.tono_effettivo(id).priorita())
    })?;
    Some(Prestito { ospite, cede })
}

/// Le voci del menu di «in prestito» (F6, D11): id e testo, col nome intero di chi ha ceduto.
pub const TIENI_QUI: &str = "tieni";
pub const RIMETTI: &str = "rimetti";
pub fn voci_prestito(cede: &str) -> [(&'static str, String); 2] {
    [(TIENI_QUI, "Tieni qui".into()), (RIMETTI, format!("Rimetti {cede}"))]
}

/// Il nome del pulsante «in prestito» per Narrator.
pub fn nome_prestito(ospite: &str, cede: &str) -> String {
    format!("{ospite}, in prestito al posto di {cede}")
}

/// A chi ha ceduto il posto: «ad Agenda», «a Mail».
pub fn torna_da(ospite: &str) -> String {
    let a = if ospite.starts_with(['a', 'A']) { "ad" } else { "a" };
    format!("{a} {ospite}")
}

/// Tessere = i primi 4 fissati nell'ordine, con l'ospite al posto del quarto se c'è un prestito (deciso
/// prima, `Registro::prestito`: qui i toni non lo toccano); compatti = gli altri con un tono che non è Calmo né
/// Vuoto (tranne il modulo della voce mostrata), al più 3,
/// nell'ordine; `altri` = quanti ne restano con qualcosa da dire; `tutte` = vero con più di 4 moduli.
/// Chi ha ceduto il posto è sempre il primo compatto e dice che tornerà, anche se è il modulo della voce (D14).
/// Fuori dalle tessere un modulo «ha qualcosa da dire» con ogni tono tranne calmo e vuoto (al
/// lavoro, fatto, guarda, errore, aspetta e anche fermo: non raggiungibile è una notizia). Il
/// modulo della voce che ti aspetta già mostrata (`Registro::modulo_voce`) non dà anche un
/// compatto: niente doppione. Nessuna rotazione e nessun ordine per urgenza: i compatti seguono
/// l'ordine dell'utente.
pub fn dividi_orologio(registro: &Registro) -> DivisioneOrologio {
    let ordine = registro.ordine();
    let n = ordine.len();
    let posto = |id: &str| ordine.iter().position(|m| m.id == id);
    let prestito = registro.prestito();
    let mut tessere = fissate(registro);
    if let Some((quarta, p)) = tessere.get_mut(PER_RIGA - 1).zip(prestito) {
        *quarta = p.ospite;
    }
    let muto = |tono: Tono| matches!(tono, Tono::Calmo | Tono::Vuoto);
    let ha_ceduto = |id: &str| prestito.is_some_and(|p| p.cede == id);
    let altri_da_dire = ordine
        .iter()
        .enumerate()
        .filter(|(_, m)| !tessere.contains(&m.id) && !ha_ceduto(m.id) && registro.modulo_voce() != Some(m.id))
        .map(|(i, _)| i)
        .filter(|&i| !muto(registro.tono_effettivo(ordine[i].id)));
    let da_dire: Vec<usize> = prestito.and_then(|p| posto(p.cede)).into_iter().chain(altri_da_dire).collect();
    let compatti = da_dire
        .iter()
        .take(COMPATTI)
        .map(|&i| {
            let m = ordine[i];
            let tono = registro.tono_effettivo(m.id);
            let mut dice = vec![m.nome.to_owned()];
            if !muto(tono) {
                dice.push(tono.per_narrator().to_owned());
            }
            if let Some(ospite) = prestito.filter(|p| p.cede == m.id).and_then(|p| registro.identita(p.ospite)) {
                dice.push(format!("ha ceduto il posto {}", torna_da(ospite.nome)));
            }
            Compatto {
                id: m.id,
                nome_breve: m.nome_breve.to_owned(),
                valore: if muto(tono) { TORNA.to_owned() } else { tono.parola().to_owned() },
                tono,
                narratore: format!("{}, modulo {} di {n}", dice.join(", "), i + 1),
            }
        })
        .collect();
    let ospite = prestito.and_then(|p| posto(p.ospite));
    DivisioneOrologio { tessere, compatti, altri: da_dire.len().saturating_sub(COMPATTI), tutte: n > PER_RIGA, ospite }
}

/// «+N» della fascia per `altri` moduli che hanno qualcosa da dire senza un compatto, e la frase
/// per Narrator; vuoti senza altri.
pub fn altri(n: usize) -> (String, String) {
    match n {
        0 => (String::new(), String::new()),
        1 => ("+1".to_owned(), "Un altro modulo ha qualcosa da dire".to_owned()),
        n => (format!("+{n}"), format!("Altri {n} moduli hanno qualcosa da dire")),
    }
}

/// Quanti moduli hanno una scheda nella barra (spec §5.4): i primi con una pagina.
pub const MODULI_DOCK: usize = 6;

/// L'id della scheda «Tutte le app»: non è di nessun modulo.
pub const TUTTE: &str = "tutte";

/// Il nome per Narrator di «Tutte le app», uguale sulla scheda e nella fascia (spec §5.7).
pub fn nome_tutte(moduli: usize) -> String {
    format!("Tutte le app, {moduli} moduli")
}

/// Una scheda inattiva: solo l'icona, in un cerchio di 36.
const INATTIVA: f32 = 36.0;
/// La scheda attiva: margine sinistro, icona, spazio fra icona e nome, (nome), margine destro.
const MARGINE_SINISTRO: f32 = 12.0;
const ICONA: f32 = 18.0;
const SPAZIO_ICONA: f32 = 8.0;
const MARGINE_DESTRO: f32 = 14.0;
/// Accanto all'icona di «Tutte le app» a riposo c'è il totale: margine sinistro dell'icona (com'è al centro
/// del cerchio di 36) e margine destro del numero.
const MARGINE_ICONA: f32 = 9.0;
const MARGINE_CONTEGGIO: f32 = 12.0;
/// Dopo la Panoramica e prima di «Tutte le app»: il divisore (1) e i suoi margini (12 in tutto).
const DIVISORE: f32 = 1.0 + 12.0;
/// Spazio fra due schede.
const PASSO: f32 = 2.0;

/// `(x, larghezza)` di ogni scheda: inattiva 36; attiva 12 + 18 + 8 + nome + 14, col nome misurato
/// coi caratteri incorporati (`Stile::Etichetta`, lo stesso stile con cui Slint lo disegna) e
/// arrotondato in su al pixel. Dopo la prima (la Panoramica) c'è il divisore. `attiva` fuori
/// dall'elenco (una vista che non è una scheda): tutte inattive. I nomi arrivano già maiuscoli. Con un
/// `conteggio` l'ultima è «Tutte le app»: prima un altro divisore e, a riposo, il numero accanto all'icona.
pub fn geometria_schede(nomi: &[&str], attiva: usize, conteggio: Option<&str>) -> Vec<(f32, f32)> {
    let mut x = 0.0;
    nomi.iter()
        .enumerate()
        .map(|(i, nome)| {
            let conteggio = conteggio.filter(|_| i + 1 == nomi.len());
            if i == 1 || conteggio.is_some() {
                x += DIVISORE;
            }
            let w = if i == attiva {
                MARGINE_SINISTRO + ICONA + SPAZIO_ICONA + larghezza(nome, Stile::Etichetta).ceil() + MARGINE_DESTRO
            } else if let Some(n) = conteggio {
                MARGINE_ICONA + ICONA + SPAZIO_ICONA + larghezza(n, Stile::Etichetta).ceil() + MARGINE_CONTEGGIO
            } else {
                INATTIVA
            };
            let posto = (x, w);
            x += w + PASSO;
            posto
        })
        .collect()
}

/// Il segno della scheda (variante «misto», spec §5.3): occhietti solo per «ti aspetta» (1) e
/// «guarda presto» (2); gli altri toni non hanno segno sulla scheda (lo dicono la carta e Narrator).
pub fn segno(tono: Tono) -> i32 {
    match tono {
        Tono::Aspetta => 1,
        Tono::Guarda => 2,
        _ => 0,
    }
}

/// Il nome per Narrator: «{nome}[, {stato}], scheda {i} di {n}» (i da 1). Lo stato c'è per ogni
/// tono che ha una parola (al lavoro, fatto…), anche quando la scheda non ha segno.
pub fn narratore(nome: &str, tono: Tono, posizione: usize, quante: usize) -> String {
    let stato = tono.per_narrator();
    if stato.is_empty() {
        format!("{nome}, scheda {} di {quante}", posizione + 1)
    } else {
        format!("{nome}, {stato}, scheda {} di {quante}", posizione + 1)
    }
}

#[cfg(test)]
mod test {
    use super::*;

    const NOMI: [&str; 5] = ["PANORAMICA", "AGENTI", "CASA", "PC", "COLLEG."];

    /// Le x crescono e le schede non si toccano (passo 2, divisore dopo la prima).
    fn senza_sovrapposizioni(g: &[(f32, f32)]) {
        for coppia in g.windows(2) {
            let ((x0, w0), (x1, _)) = (coppia[0], coppia[1]);
            assert!(x1 >= x0 + w0 + PASSO, "sovrapposte: {g:?}");
        }
    }

    #[test]
    fn geometria_delle_schede() {
        let g = geometria_schede(&NOMI, 0, None);
        assert_eq!(g.len(), 5);
        assert!(g[0].1 > INATTIVA, "la Panoramica attiva è larga col nome: {g:?}");
        assert!(g[1..].iter().all(|&(_, w)| w == INATTIVA), "{g:?}");
        assert_eq!(g[0].0, 0.0);
        assert_eq!(g[1].0, g[0].1 + PASSO + DIVISORE, "divisore dopo la Panoramica");
        senza_sovrapposizioni(&g);

        let g = geometria_schede(&NOMI, 2, None);
        assert!(g[2].1 > INATTIVA, "la terza (Casa) larga: {g:?}");
        assert_eq!(g[0].1, INATTIVA, "la Panoramica torna a 36");
        assert_eq!(g[1].1, INATTIVA);
        senza_sovrapposizioni(&g);
        // Larghezza della scheda attiva: 12 + 18 + 8 + nome + 14, col nome misurato.
        let nome = larghezza("CASA", Stile::Etichetta).ceil();
        assert_eq!(g[2].1, 12.0 + 18.0 + 8.0 + nome + 14.0);

        // Una vista che non è una scheda: tutte inattive.
        assert!(geometria_schede(&NOMI, 9, None).iter().all(|&(_, w)| w == INATTIVA));
    }

    #[test]
    fn segni_e_nomi_per_narrator() {
        assert_eq!(segno(Tono::Aspetta), 1);
        assert_eq!(segno(Tono::Guarda), 2);
        for t in [Tono::Vuoto, Tono::Calmo, Tono::Attivo, Tono::Fatto, Tono::Errore, Tono::Fermo] {
            assert_eq!(segno(t), 0, "{t:?}");
        }
        assert_eq!(narratore("Agenti", Tono::Aspetta, 1, 5), "Agenti, ti aspetta, scheda 2 di 5");
        assert_eq!(narratore("Casa", Tono::Attivo, 2, 5), "Casa, al lavoro, scheda 3 di 5");
        assert_eq!(narratore("Panoramica", Tono::Calmo, 0, 5), "Panoramica, scheda 1 di 5");
    }

    fn composizione() -> Composizione {
        Composizione { azioni: vec![true, true, false, true], schede: 5, volume: true, ..Composizione::default() }
    }

    #[test]
    fn ordine_tab_della_spec() {
        let schede: Vec<i32> = (200..205).collect();
        let mut atteso = vec![0, 1, 2, 3, 4, 6, 7];
        atteso.extend(&schede);
        atteso.extend([300, 310, 320]);
        assert_eq!(ordine_tab(&composizione()), atteso, "senza voce");

        let con_voce = ordine_tab(&Composizione { voce: true, altre: true, ..composizione() });
        assert_eq!(con_voce[..4], [100, 101, 102, 0], "con voce e «+N»");
        assert_eq!(con_voce.len(), atteso.len() + 3);
        let senza_altre = ordine_tab(&Composizione { voce: true, ..composizione() });
        assert_eq!(senza_altre[..3], [100, 101, 0], "senza «+N»");

        let senza_volume = ordine_tab(&Composizione { volume: false, ..composizione() });
        assert!(!senza_volume.contains(&310), "{senza_volume:?}");
        assert_eq!(senza_volume[senza_volume.len() - 2..], [300, 320]);

        // C11: «N in attesa ›» subito dopo la voce (qui assente), prima delle carte.
        let in_attesa = ordine_tab(&Composizione { in_attesa: true, ..composizione() });
        assert_eq!(in_attesa[..2], [330, 0], "«N in attesa ›» prima delle carte");
        let tutto = ordine_tab(&Composizione { voce: true, altre: true, in_attesa: true, ..composizione() });
        assert_eq!(tutto[..5], [100, 101, 102, 330, 0]);
        // «Non disturbare ×» sta prima di «N in attesa ›», come nella riga alta.
        let silenzio = ordine_tab(&Composizione { non_disturbare: true, in_attesa: true, ..composizione() });
        assert_eq!(silenzio[..3], [340, 330, 0]);
        assert_eq!(ordine_tab(&Composizione { non_disturbare: true, ..composizione() })[..2], [340, 0]);
        // Le costanti sono quelle della spec.
        assert_eq!((ID_NEGA, ID_CONSENTI, ID_ALTRE, ID_SCHEDA, ID_RICERCA, ID_VOLUME, ID_MENU, ID_IN_ATTESA), (100, 101, 102, 200, 300, 310, 320, 330));
        assert_eq!(ID_NON_DISTURBARE, 340);
    }

    /// G0.2: fino a 4 moduli una riga (sotto l'orologio grande), da 5 a 8 due righe.
    #[test]
    fn righe_per_moduli() {
        for n in 1..=4 {
            assert_eq!(righe(n), 1, "{n} moduli");
        }
        for n in 5..=8 {
            assert_eq!(righe(n), 2, "{n} moduli");
        }
    }

    /// G0.2: con 5+ moduli la voce copre la prima riga, e solo finché si vede.
    #[test]
    fn carte_coperte_dalla_voce() {
        for k in 0..4 {
            assert!(coperta(k, 5, true), "carta {k} con 5 moduli e la voce");
            assert!(coperta(k, 8, true), "carta {k} con 8 moduli e la voce");
            assert!(!coperta(k, 8, false), "carta {k} senza voce");
            assert!(!coperta(k, 4, true), "carta {k} con 4 moduli: la voce sta al posto dell'orologio");
        }
        for k in 4..8 {
            assert!(!coperta(k, 8, true), "la seconda riga non è mai coperta: carta {k}");
        }
    }

    /// G0.2: otto carte, tre con l'azione (1, 5, 6). Con la voce: «Nega», «Consenti», poi solo le
    /// carte della seconda riga (le coperte 0–3 non sono tappe), schede, ricerca, volume, menu.
    /// Senza voce tutte e otto, corpo e azione dove c'è.
    #[test]
    fn tab_con_otto_moduli() {
        let otto = Composizione {
            azioni: vec![false, true, false, false, false, true, true, false],
            schede: 5,
            volume: true,
            ..Composizione::default()
        };
        let mut atteso = vec![100, 101, 8, 10, 11, 12, 13, 14];
        atteso.extend(200..205);
        atteso.extend([300, 310, 320]);
        assert_eq!(ordine_tab(&Composizione { voce: true, ..otto.clone() }), atteso, "con la voce");

        let mut atteso = vec![0, 2, 3, 4, 6, 8, 10, 11, 12, 13, 14];
        atteso.extend(200..205);
        atteso.extend([300, 310, 320]);
        assert_eq!(ordine_tab(&otto), atteso, "senza voce");
        // Nella pagina 0 le carte oltre i posti non ci sono.
        let nove = Composizione { azioni: vec![true; 9], ..Composizione::default() };
        assert!(!ordine_tab(&nove).contains(&16), "il posto 8 è della pagina dopo");
    }

    // ─── F6, Task 1: le pagine della Griglia ───

    #[test]
    fn pagine_per_moduli() {
        for (moduli, attese) in [(0, 1), (1, 1), (8, 1), (9, 2), (12, 2), (16, 2), (17, 3)] {
            assert_eq!(pagine(moduli), attese, "{moduli} moduli");
        }
        assert_eq!(carte_della_pagina(1, 9), 8..9);
        assert_eq!(carte_della_pagina(1, 12), 8..12);
        assert_eq!(carte_della_pagina(5, 9), 8..9, "oltre l'ultima: l'ultima");
        assert_eq!(carte_della_pagina(0, 3), 0..3);
        assert_eq!(carte_della_pagina(0, 0), 0..0);
    }

    #[test]
    fn coperte_in_ogni_pagina() {
        let coperte = |moduli, voce| (0..moduli).filter(|&k| coperta(k, moduli, voce)).collect::<Vec<_>>();
        assert_eq!(coperte(12, true), [0, 1, 2, 3, 8, 9, 10, 11], "libere 4–7");
        assert!(coperte(4, true).is_empty());
        assert!(coperte(12, false).is_empty());
    }

    #[test]
    fn tab_nella_pagina() {
        let nove = Composizione { azioni: vec![true; 9], schede: 1, ..Composizione::default() };
        let mut atteso: Vec<i32> = (0..16).collect();
        atteso.extend([200, 300, 320]);
        assert_eq!(ordine_tab(&nove), atteso, "pagina 0");
        let due = Composizione { pagina: 1, ..nove };
        assert_eq!(ordine_tab(&due), [16, 17, 200, 300, 320], "pagina 1");
        assert_eq!(ordine_tab(&Composizione { voce: true, ..due }), [100, 101, 200, 300, 320], "coperta");
    }

    /// `n` moduli senza azioni, sulla pagina data.
    fn griglia(n: usize, pagina: usize, voce: bool) -> Composizione {
        Composizione { azioni: vec![false; n], schede: 5, volume: true, pagina, voce, in_attesa: voce, ..Composizione::default() }
    }

    fn salto(pagina: usize, fuoco: i32) -> Option<Salto> {
        Some(Salto { pagina, fuoco })
    }

    #[test]
    fn frecce_fra_righe_e_pagine() {
        use Gesto::*;
        let (p0, p1) = (griglia(12, 0, false), griglia(12, 1, false));
        assert_eq!(naviga(&p0, 4, Giu), salto(0, 12));
        assert_eq!(naviga(&p0, 12, Su), salto(0, 4));
        assert_eq!(naviga(&p0, 14, Destra), salto(1, 16));
        assert_eq!(naviga(&p1, 16, Sinistra), salto(0, 14));
        assert_eq!(naviga(&p1, 16, Giu), None, "la pagina 2 ha una riga sola");
        assert_eq!(naviga(&p1, 22, Destra), None, "non c'è una pagina 3");
        assert_eq!(naviga(&p0, 0, Sinistra), None);
        assert_eq!(naviga(&p0, 4, Su), None, "già nella prima riga");
        assert_eq!(naviga(&p0, 12, Giu), None, "già nella seconda");
        assert_eq!(naviga(&p0, 2, Destra), salto(0, 4), "dentro la pagina");
        assert_eq!(naviga(&p0, 8, Sinistra), salto(0, 6), "da una riga all'altra");
        assert_eq!(naviga(&p0, -1, Giu), salto(0, 0), "nessun fuoco: la prima carta");
        assert_eq!(naviga(&p0, -1, Destra), salto(0, 0));
        assert_eq!(naviga(&p0, -1, Sinistra), None);
        // Sei moduli: nella colonna 3 la seconda riga non ha carte, si va all'ultima.
        assert_eq!(naviga(&griglia(6, 0, false), 6, Giu), salto(0, 10));
        // Una pagina riportata nei limiti.
        assert_eq!(naviga(&griglia(9, 5, false), 16, Sinistra), salto(0, 14));
    }

    /// Con le azioni: → corpo, azione, corpo; ↑ e ↓ finiscono sempre sul corpo.
    #[test]
    fn frecce_fra_corpo_e_azione() {
        use Gesto::*;
        let c = Composizione { azioni: vec![true; 9], ..Composizione::default() };
        assert_eq!(naviga(&c, 0, Destra), salto(0, 1));
        assert_eq!(naviga(&c, 1, Destra), salto(0, 2));
        assert_eq!(naviga(&c, 2, Sinistra), salto(0, 1));
        assert_eq!(naviga(&c, 9, Su), salto(0, 0), "dall'azione al corpo");
        assert_eq!(naviga(&c, 1, Giu), salto(0, 8));
        assert_eq!(naviga(&c, 14, Destra), salto(0, 15), "l'azione è ancora della pagina");
        assert_eq!(naviga(&c, 15, Destra), salto(1, 16));
        assert_eq!(naviga(&Composizione { pagina: 1, ..c }, 16, Sinistra), salto(0, 14), "al corpo dell'ultima");
    }

    #[test]
    fn frecce_con_la_voce() {
        use Gesto::*;
        let (p0, p1) = (griglia(12, 0, true), griglia(12, 1, true));
        assert_eq!(naviga(&p0, 12, Su), salto(0, -1), "sopra c'è la voce");
        assert_eq!(naviga(&p0, ID_NEGA, Giu), salto(0, 8));
        assert_eq!(naviga(&p0, 14, Destra), salto(1, -1), "la pagina dopo è tutta coperta");
        assert_eq!(naviga(&p0, ID_NEGA, Destra), salto(0, ID_CONSENTI));
        // Come oggi: ciò che Tab mette fra voce e carte («N in attesa ›») ferma ←/→.
        assert_eq!(naviga(&p0, ID_CONSENTI, Destra), None, "in mezzo c'è «N in attesa ›»");
        assert_eq!(naviga(&p0, 8, Sinistra), None);
        let senza = Composizione { in_attesa: false, ..p0.clone() };
        assert_eq!(naviga(&senza, ID_CONSENTI, Destra), salto(0, 8), "dalla voce alle carte");
        assert_eq!(naviga(&senza, 8, Sinistra), salto(0, ID_CONSENTI));
        assert_eq!(naviga(&p0, ID_NEGA, Sinistra), None);
        assert_eq!(naviga(&p0, -1, Su), salto(0, -1));
        assert_eq!(naviga(&p0, ID_NEGA, Su), None);
        // Pagina tutta coperta: restano i bersagli della voce.
        assert_eq!(naviga(&p1, ID_NEGA, Sinistra), salto(0, 14));
        assert_eq!(naviga(&p1, ID_CONSENTI, Destra), None, "non c'è una pagina 3");
        assert_eq!(naviga(&p1, ID_NEGA, Giu), None, "nessuna carta");
        assert_eq!(naviga(&p1, -1, Sinistra), None, "senza fuoco ← non volta");
        // La pagina 2 con la seconda riga: dalla sua prima carta ← torna indietro, anche se in
        // mezzo Tab ha «N in attesa ›».
        for n in [13, 14, 16] {
            assert_eq!(naviga(&griglia(n, 0, true), 14, Destra), salto(1, 24), "{n} moduli");
            assert_eq!(naviga(&griglia(n, 1, true), 24, Sinistra), salto(0, 14), "{n} moduli");
        }
        // ↓ da fuori delle carte (scheda, «N in attesa ›»): la prima carta raggiungibile.
        assert_eq!(naviga(&p0, ID_SCHEDA, Giu), salto(0, 8));
        assert_eq!(naviga(&p0, ID_IN_ATTESA, Giu), salto(0, 8));
    }

    /// Una voce con un pulsante solo: quello che manca non è una tappa, e dall'altro ← volta pagina.
    #[test]
    fn voce_con_un_pulsante_solo() {
        use Gesto::*;
        let p1 = griglia(12, 1, true);
        let solo_altro = Composizione { senza_nega: true, ..p1.clone() };
        assert_eq!(ordine_tab(&solo_altro)[..2], [ID_CONSENTI, ID_IN_ATTESA]);
        assert_eq!(naviga(&solo_altro, ID_CONSENTI, Sinistra), salto(0, 14));
        let solo_nega = Composizione { senza_altro: true, ..p1 };
        assert_eq!(ordine_tab(&solo_nega)[..2], [ID_NEGA, ID_IN_ATTESA]);
        assert_eq!(naviga(&solo_nega, ID_NEGA, Sinistra), salto(0, 14));
        assert_eq!(naviga(&solo_nega, ID_NEGA, Destra), None);
    }

    #[test]
    fn pag_tiene_la_posizione() {
        use Gesto::*;
        let (p0, p1) = (griglia(12, 0, false), griglia(12, 1, false));
        assert_eq!(naviga(&p0, 4, PaginaGiu), salto(1, 20));
        assert_eq!(naviga(&p0, 12, PaginaGiu), salto(1, 22));
        assert_eq!(naviga(&p0, 5, PaginaGiu), salto(1, 20), "sempre sul corpo");
        assert_eq!(naviga(&p0, ID_SCHEDA, PaginaGiu), salto(1, ID_SCHEDA), "il fuoco fuori dalle carte resta");
        assert_eq!(naviga(&p1, 16, PaginaGiu), None);
        assert_eq!(naviga(&p0, 0, PaginaSu), None);
        assert_eq!(naviga(&p1, 20, PaginaSu), salto(0, 4));
        assert_eq!(naviga(&griglia(9, 0, true), 8, PaginaGiu), salto(1, -1), "coperta, seconda riga vuota");
        // Posto coperto: la stessa colonna della seconda riga, o l'ultima carta.
        assert_eq!(naviga(&griglia(16, 0, true), 2, PaginaGiu), salto(1, 26));
        assert_eq!(naviga(&griglia(14, 0, true), 6, PaginaGiu), salto(1, 26));
        // Tornando dalla pagina 2 coperta: il fuoco sulla voce resta.
        assert_eq!(naviga(&griglia(12, 1, true), ID_NEGA, PaginaSu), salto(0, ID_NEGA));
    }

    #[test]
    fn naviga_nell_orologio() {
        use Gesto::*;
        let c = Composizione { tessere: Some(vec![0, 2, 3, 4]), ..griglia(12, 0, false) };
        assert_eq!(naviga(&c, 0, Destra), salto(0, 4));
        assert_eq!(naviga(&c, 4, Sinistra), salto(0, 0));
        assert_eq!(naviga(&c, 8, Destra), None, "dall'ultima tessera non si va oltre");
        assert_eq!(naviga(&c, -1, Giu), salto(0, 0), "alla prima tessera");
        assert_eq!(naviga(&c, 0, Giu), None);
        assert_eq!(naviga(&c, 0, Su), None);
        assert_eq!(naviga(&c, 0, PaginaGiu), None);
        assert_eq!(naviga(&c, 0, PaginaSu), None);
        let voce = Composizione { voce: true, ..c.clone() };
        assert_eq!(naviga(&voce, 4, Su), salto(0, -1), "il bersaglio della voce lo sceglie il pannello");
        assert_eq!(naviga(&voce, ID_NEGA, Giu), salto(0, 0));
        // La pagina lì non esiste: qualunque sia quella della Griglia, il salto dice 0.
        let c = Composizione { pagina: 1, ..c };
        assert_eq!(naviga(&c, 0, Destra), salto(0, 4));
    }

    #[test]
    fn gesti_dagli_indici_di_slint() {
        use Gesto::*;
        let tutti: Vec<_> = (0..6).map(Gesto::da_indice).collect();
        assert_eq!(tutti, [Destra, Sinistra, Su, Giu, PaginaSu, PaginaGiu].map(Some));
        assert_eq!((Gesto::da_indice(-1), Gesto::da_indice(6)), (None, None));
    }

    #[test]
    fn prossimo_in_giro() {
        let ordine = ordine_tab(&composizione());
        assert_eq!(prossimo(&ordine, 0, true), 1);
        assert_eq!(prossimo(&ordine, 1, true), 2);
        assert_eq!(prossimo(&ordine, 4, true), 6, "la carta senza azione salta il secondo passo");
        assert_eq!(prossimo(&ordine, 6, false), 4);
        assert_eq!(prossimo(&ordine, 320, true), 0, "da «⋯» si torna in cima");
        assert_eq!(prossimo(&ordine, 0, false), 320, "dalla prima indietro: «⋯»");
        assert_eq!(prossimo(&ordine, -1, true), 0, "nessun fuoco: il primo");
        assert_eq!(prossimo(&ordine, -1, false), 320, "nessun fuoco indietro: l'ultimo");
        assert_eq!(prossimo(&ordine, 100, true), 0, "la voce sparita: il primo");
        assert_eq!(prossimo(&[], 5, true), 5);
    }

    /// La fascia dell'Orologio per regola (spec §5.5, 07 §3.1.2): «Niente ti aspetta», con gli
    /// avvisi come bersaglio a parte («2 avvisi», la freccia è un'icona); al primo avvio i moduli
    /// che non hanno ancora dato dati. Il nome per Narrator senza «·» né freccia.
    #[test]
    fn fascia_per_regola() {
        let c = |a, g, i| contatore([a + g + i, a, g, i]);
        let f = fascia(None, 0);
        assert_eq!((f.testo.as_str(), f.avvisi.as_str(), f.nome.as_str()), ("Niente ti aspetta", "", "Niente ti aspetta"));
        let f = fascia(c(0, 0, 2).as_ref(), 0);
        assert_eq!((f.testo.as_str(), f.avvisi.as_str()), ("Niente ti aspetta", "2 avvisi"));
        assert_eq!(f.come_si_legge(), "Niente ti aspetta · 2 avvisi ›");
        assert_eq!(fascia(c(0, 0, 1).as_ref(), 0).avvisi, "1 avviso");
        // Il contatore della fascia è quello della riga alta: dice il livello più alto.
        assert_eq!(fascia(c(0, 2, 3).as_ref(), 0).avvisi, "2 da guardare");
        let f = fascia(None, 3);
        assert_eq!(f.come_si_legge(), "Avvio in corso · 3 moduli in attesa di dati");
        assert_eq!(f.nome, "Avvio in corso, 3 moduli in attesa di dati");
        assert_eq!(fascia(None, 1).testo, "Avvio in corso · 1 modulo in attesa di dati");
        assert_eq!(fascia(c(0, 0, 2).as_ref(), 1).come_si_legge(), "Avvio in corso · 1 modulo in attesa di dati · 2 avvisi ›");
    }

    /// Giro grafico, Task 11a (3A): il contatore dice il livello più alto, con la sua parola e il
    /// suo livello (il colore lo dà `Tema.colore-livello`, provato in `contatore_dice_il_livello`
    /// del pannello); Narrator dice tutti i livelli. Tre casi: un permesso con altre voci, due da
    /// guardare, solo informazioni.
    #[test]
    fn contatore_testo_livello_e_nome() {
        // Un permesso e quattro «quando vuoi».
        let c = contatore([5, 1, 0, 4]).expect("ci sono voci");
        assert_eq!((c.testo.as_str(), c.livello), ("1 ti aspetta", Livello::Bloccante));
        assert_eq!(c.nome, "In attesa: 1 ti aspetta, 4 quando vuoi");
        // Due da guardare presto.
        let c = contatore([2, 0, 2, 0]).expect("ci sono voci");
        assert_eq!((c.testo.as_str(), c.livello, c.nome.as_str()), ("2 da guardare", Livello::Attenzione, "In attesa: 2 da guardare"));
        // Solo informazioni.
        let c = contatore([5, 0, 0, 5]).expect("ci sono voci");
        assert_eq!((c.testo.as_str(), c.livello, c.nome.as_str()), ("5 avvisi", Livello::Informazione, "In attesa: 5 quando vuoi"));
        assert_eq!(contatore([1, 0, 0, 1]).map(|c| c.testo), Some("1 avviso".to_owned()));
        // Più permessi: il plurale; tutti e tre i livelli nel nome.
        let c = contatore([6, 2, 1, 3]).expect("ci sono voci");
        assert_eq!(c.testo, "2 ti aspettano");
        assert_eq!(c.nome, "In attesa: 2 ti aspettano, 1 da guardare, 3 quando vuoi");
        assert_eq!(contatore([0, 0, 0, 0]), None, "senza voci niente contatore");
    }

    /// La scelta salvata: vuota, «griglia» e ogni valore sconosciuto (anche il «quadranti» di
    /// prima) = Griglia; solo «orologio» = Orologio. Andata e ritorno.
    #[test]
    fn modo_dalla_configurazione() {
        for s in ["", "griglia", "quadranti", "boh", "Orologio "] {
            assert_eq!(ModoPanoramica::da_config(s), ModoPanoramica::Griglia, "«{s}»");
        }
        assert_eq!(ModoPanoramica::da_config("orologio"), ModoPanoramica::Orologio);
        for m in [ModoPanoramica::Griglia, ModoPanoramica::Orologio] {
            assert_eq!(ModoPanoramica::da_config(m.come_str()), m);
            assert_eq!(ModoPanoramica::da_indice(m.indice()), m);
        }
        assert_eq!((ModoPanoramica::Griglia.indice(), ModoPanoramica::Orologio.indice()), (0, 1));
        assert_eq!(ModoPanoramica::da_indice(7), ModoPanoramica::Griglia, "un indice sconosciuto: Griglia");
    }

    // ─── G0.3: l'Orologio oltre 4 moduli ───

    /// `n` moduli di prova coi fissati dati (`fissati[k]` per «prova{k+1}») e i toni dati
    /// (`toni[k]`, gli altri Calmo).
    fn registro_di_prova(n: usize, fissati: &[bool], toni: &[(usize, Tono)]) -> Registro {
        use casa_core::config::{ConfigModulo, Extra};
        let moduli = crate::moduli::prove(n);
        let config: Vec<ConfigModulo> = moduli
            .iter()
            .enumerate()
            .map(|(k, m)| ConfigModulo { id: m.id.into(), fissato: fissati.get(k).copied().unwrap_or(true), attivo: true, extra: Extra::new() })
            .collect();
        let mut r = Registro::con_moduli(&config, &moduli);
        for (k, m) in moduli.iter().enumerate() {
            let tono = toni.iter().find(|(i, _)| *i == k).map_or(Tono::Calmo, |&(_, t)| t);
            let riassunto = crate::moduli::Riassunto {
                tono,
                titolo: "Prova".into(),
                titolo_intero: None,
                titolo_numerico: false,
                sec: "Riga".into(),
                sec_intera: "Riga".into(),
                azione: None,
                r1: crate::moduli::R1::default(),
                misura: None,
            };
            r.aggiorna(m.id, riassunto).expect("riassunto di prova nella carta");
        }
        r
    }

    /// Sei moduli fissati, il 5° al lavoro, il 6° calmo: tessere i primi 4, un compatto (il 5°, col
    /// valore = la parola del tono), nessun altro, «Tutte le app».
    #[test]
    fn orologio_con_sei_moduli() {
        let r = registro_di_prova(6, &[], &[(4, Tono::Attivo)]);
        let d = dividi_orologio(&r);
        assert_eq!(d.tessere, ["prova1", "prova2", "prova3", "prova4"]);
        assert_eq!(
            d.compatti,
            [Compatto {
                id: "prova5",
                nome_breve: "Prova 5".into(),
                valore: Tono::Attivo.parola().into(),
                tono: Tono::Attivo,
                narratore: "Prova 5, al lavoro, modulo 5 di 6".into(),
            }]
        );
        assert_eq!((d.altri, d.tutte), (0, true));
    }

    /// Otto moduli, gli ultimi 4 tutti sopra Calmo: tre compatti nell'ordine, uno in più («+1»).
    #[test]
    fn compatti_al_piu_tre() {
        let toni = [(4, Tono::Guarda), (5, Tono::Errore), (6, Tono::Fatto), (7, Tono::Aspetta)];
        let d = dividi_orologio(&registro_di_prova(8, &[], &toni));
        let ids: Vec<&str> = d.compatti.iter().map(|c| c.id).collect();
        assert_eq!(ids, ["prova5", "prova6", "prova7"], "nell'ordine, non per urgenza");
        assert_eq!(d.compatti[2].valore, "Fatto");
        assert_eq!((d.altri, d.tutte), (1, true));
        assert_eq!(altri(1), ("+1".to_owned(), "Un altro modulo ha qualcosa da dire".to_owned()));
        assert_eq!(altri(3), ("+3".to_owned(), "Altri 3 moduli hanno qualcosa da dire".to_owned()));
        assert_eq!(altri(0), (String::new(), String::new()));
        // Calmo e vuoto non hanno niente da dire (fermo sì: `fermo_diventa_compatto`).
        let d = dividi_orologio(&registro_di_prova(7, &[], &[(4, Tono::Calmo), (5, Tono::Vuoto)]));
        assert!(d.compatti.is_empty() && d.altri == 0 && d.tutte, "{d:?}");
    }

    /// Correzione dopo la revisione: un modulo fermo (non raggiungibile) ha qualcosa da dire e
    /// diventa compatto, con la sua parola («Fermo») e «non risponde» per Narrator.
    #[test]
    fn fermo_diventa_compatto() {
        let d = dividi_orologio(&registro_di_prova(6, &[], &[(4, Tono::Fermo), (5, Tono::Vuoto)]));
        let compatti: Vec<(&str, &str)> = d.compatti.iter().map(|c| (c.id, c.valore.as_str())).collect();
        assert_eq!(compatti, [("prova5", "Fermo")], "il fermo sì, il vuoto no");
        assert_eq!(d.compatti[0].narratore, "Prova 5, non risponde, modulo 5 di 6");
    }

    /// Correzione dopo la revisione: il modulo della voce già mostrata (al posto dell'orologio) non
    /// dà anche un compatto. Risolta la voce, torna compatto se il suo tono lo vuole.
    #[test]
    fn voce_mostrata_niente_doppione() {
        let mut r = registro_di_prova(6, &[], &[(4, Tono::Attivo)]);
        r.livelli_voci(&[("prova5", Livello::Bloccante), ("prova6", Livello::Bloccante)]);
        r.modulo_della_voce(Some("prova5"));
        let ids: Vec<&str> = dividi_orologio(&r).compatti.iter().map(|c| c.id).collect();
        assert_eq!(ids, ["prova6"], "prova5 sta già nella voce; prova6 (un'altra voce, non mostrata) sì");
        // Risolte le voci: prova5 torna compatto col suo tono, prova6 (calmo) no.
        r.livelli_voci(&[]);
        r.modulo_della_voce(None);
        let d = dividi_orologio(&r);
        let compatti: Vec<(&str, &str)> = d.compatti.iter().map(|c| (c.id, c.valore.as_str())).collect();
        assert_eq!(compatti, [("prova5", "Al lavoro")]);
    }

    /// Con il 2° non fissato le tessere sono 1°, 3°, 4°, 5°; il 2°, se ha qualcosa da dire, va
    /// nei compatti.
    #[test]
    fn non_fissato_non_e_tessera() {
        let d = dividi_orologio(&registro_di_prova(6, &[true, false], &[(1, Tono::Attivo)]));
        assert_eq!(d.tessere, ["prova1", "prova3", "prova4", "prova5"]);
        let ids: Vec<&str> = d.compatti.iter().map(|c| c.id).collect();
        assert_eq!(ids, ["prova2"]);
    }

    /// Con al più 4 moduli (tutti fissati): le tessere sono loro, niente compatti né «Tutte le
    /// app», come prima di G0.3.
    #[test]
    fn orologio_fino_a_quattro_moduli_senza_compatti() {
        for n in 1..=4 {
            let d = dividi_orologio(&registro_di_prova(n, &[], &[(0, Tono::Attivo)]));
            assert_eq!(d.tessere.len(), n);
            assert!(d.compatti.is_empty() && d.altri == 0 && !d.tutte, "{n} moduli: {d:?}");
        }
        let d = dividi_orologio(&Registro::con_moduli(&[], &crate::moduli::di_f1()));
        assert_eq!(d.tessere, ["agenti", "casa", "pc", "collegamenti"]);
    }

    use casa_core::config::{ConfigModulo, Extra};

    /// `registro_di_prova` col prestito che si decide aprendo.
    fn aperto(n: usize, fissati: &[bool], toni: &[(usize, Tono)]) -> Registro {
        let mut r = registro_di_prova(n, fissati, toni);
        r.usa_prestito(decidi_prestito(&r));
        r
    }

    fn di_tono(r: &mut Registro, id: &'static str, tono: Tono) {
        let mut riassunto = r.riassunto(id).expect("il modulo").clone();
        riassunto.tono = tono;
        r.aggiorna(id, riassunto).expect("sta nella carta");
    }

    fn ospite(r: &Registro) -> Option<&'static str> {
        decidi_prestito(r).map(|p| p.ospite)
    }

    /// F6 (spec §5.5): il prestito tocca solo il quarto posto, e solo se i posti sono quattro.
    #[test]
    fn prestito_solo_al_quarto_posto() {
        let r = aperto(6, &[], &[(5, Tono::Guarda)]);
        assert_eq!(r.prestito(), Some(Prestito { ospite: "prova6", cede: "prova4" }));
        let d = dividi_orologio(&r);
        assert_eq!((&d.tessere[..], d.ospite), (&["prova1", "prova2", "prova3", "prova6"][..], Some(5)));
        assert_eq!(decidi_prestito(&registro_di_prova(4, &[], &[(3, Tono::Guarda)])), None, "quattro moduli");
        assert_eq!(decidi_prestito(&registro_di_prova(5, &[true, false, false], &[(1, Tono::Guarda)])), None, "tre tessere");
        // Il quarto fissato, non il quarto dell'ordine; l'ospite può stargli davanti.
        let r = aperto(6, &[true, false], &[(1, Tono::Errore)]);
        assert_eq!(r.prestito(), Some(Prestito { ospite: "prova2", cede: "prova5" }));
        let d = dividi_orologio(&r);
        assert_eq!((&d.tessere[..], d.ospite), (&["prova1", "prova3", "prova4", "prova2"][..], Some(1)));
        assert_eq!(dividi_orologio(&registro_di_prova(6, &[], &[(5, Tono::Guarda)])).ospite, None, "senza decisione niente prestito");
    }

    /// D10: cede il posto solo chi è calmo o vuoto, anche se il prestito c'è già.
    #[test]
    fn prestito_solo_se_il_quarto_e_calmo() {
        use Tono::*;
        for (tono, cede) in [(Calmo, true), (Vuoto, true), (Attivo, false), (Fatto, false), (Fermo, false), (Guarda, false), (Errore, false), (Aspetta, false)] {
            let mut r = registro_di_prova(6, &[], &[(3, tono), (5, Guarda)]);
            assert_eq!(ospite(&r).is_some(), cede, "{tono:?}");
            r.usa_prestito(Some(Prestito { ospite: "prova6", cede: "prova4" }));
            assert_eq!(ospite(&r).is_some(), cede, "{tono:?}, col prestito in corso");
        }
    }

    #[test]
    fn prestito_chi_puo_essere_ospite() {
        use Tono::*;
        for (tono, puo) in [(Guarda, true), (Errore, true), (Aspetta, true), (Fatto, false), (Attivo, false), (Fermo, false), (Calmo, false), (Vuoto, false)] {
            assert_eq!(ospite(&registro_di_prova(6, &[], &[(5, tono)])).is_some(), puo, "{tono:?}");
        }
        assert_eq!(ospite(&registro_di_prova(7, &[], &[(4, Guarda), (6, Aspetta)])), Some("prova7"), "il più urgente");
        assert_eq!(ospite(&registro_di_prova(7, &[], &[(5, Errore), (6, Guarda)])), Some("prova6"), "a pari merito il primo");
        assert_eq!(ospite(&registro_di_prova(7, &[], &[(5, Guarda), (6, Errore)])), Some("prova6"), "a pari merito il primo");
        assert_eq!(ospite(&registro_di_prova(6, &[], &[(0, Guarda)])), None, "chi ha già la tessera no");
    }

    #[test]
    fn prestito_mai_doppione_della_voce() {
        let mut r = registro_di_prova(7, &[], &[(4, Tono::Aspetta)]);
        r.modulo_della_voce(Some("prova5"));
        assert_eq!(ospite(&r), None);
        di_tono(&mut r, "prova7", Tono::Guarda);
        assert_eq!(ospite(&r), Some("prova7"), "tocca all'altro");
    }

    /// Chi è già ospite resta finché ha qualcosa da guardare, anche se un altro è più urgente.
    #[test]
    fn prestito_tiene_l_ospite() {
        let mut r = aperto(7, &[], &[(6, Tono::Guarda)]);
        di_tono(&mut r, "prova5", Tono::Aspetta);
        assert_eq!(ospite(&r), Some("prova7"));
        di_tono(&mut r, "prova7", Tono::Fatto);
        assert_eq!(ospite(&r), Some("prova5"));
        assert_eq!(dividi_orologio(&r).tessere[3], "prova7", "i toni da soli non toccano le tessere");
    }

    /// Chi è già stato guardato non torna ospite finché il suo tono non scende: dal riassunto o dalle voci.
    #[test]
    fn prestito_visto_non_torna() {
        let mut r = aperto(6, &[], &[(5, Tono::Guarda)]);
        r.visto("prova6");
        assert_eq!(ospite(&r), None);
        di_tono(&mut r, "prova6", Tono::Errore);
        assert_eq!(ospite(&r), None, "ancora da guardare: è sempre quello di prima");
        di_tono(&mut r, "prova6", Tono::Calmo);
        assert_eq!(ospite(&r), None);
        di_tono(&mut r, "prova6", Tono::Guarda);
        assert_eq!(ospite(&r), Some("prova6"));
        // Lo stesso con le voci.
        let mut r = registro_di_prova(6, &[], &[]);
        r.livelli_voci(&[("prova6", Livello::Attenzione)]);
        r.visto("prova6");
        r.livelli_voci(&[("prova6", Livello::Bloccante)]);
        assert_eq!(ospite(&r), None);
        r.livelli_voci(&[]);
        r.livelli_voci(&[("prova6", Livello::Attenzione)]);
        assert_eq!(ospite(&r), Some("prova6"));
        // Guardato da calmo non conta: quello che arriva dopo è nuovo.
        let mut r = registro_di_prova(6, &[], &[]);
        r.visto("prova6");
        di_tono(&mut r, "prova6", Tono::Guarda);
        assert_eq!(ospite(&r), Some("prova6"));
    }

    /// D14: chi ha ceduto è il primo compatto e dice a chi; se ha qualcosa da dire, anche quello.
    #[test]
    fn chi_ha_ceduto_nei_compatti() {
        use crate::moduli::{AGENDA, AGENTI, CASA, COLLEGAMENTI, FOCUS, MAIL, MUSICA, PC};
        assert_eq!((torna_da("Agenda"), torna_da("Mail"), torna_da("agenti")), ("ad Agenda".into(), "a Mail".into(), "ad agenti".into()));
        // Mail è l'ottava ma la quarta fissata; poi, scambiate, l'Agenda.
        for (ospite, cede, nome, testo, detto) in [
            (&AGENDA, &MAIL, "Mail", "Mail, ha ceduto il posto ad Agenda, modulo 8 di 8", "Mail, guarda presto, ha ceduto il posto ad Agenda, modulo 8 di 8"),
            (&MAIL, &AGENDA, "Agenda", "Agenda, ha ceduto il posto a Mail, modulo 8 di 8", "Agenda, guarda presto, ha ceduto il posto a Mail, modulo 8 di 8"),
        ] {
            let moduli = [&AGENTI, &FOCUS, &MUSICA, &CASA, &PC, &COLLEGAMENTI, ospite, cede];
            let fissati = ["agenti", "focus", "musica", cede.id];
            let config: Vec<ConfigModulo> =
                moduli.iter().map(|m| ConfigModulo { id: m.id.into(), fissato: fissati.contains(&m.id), attivo: true, extra: Extra::new() }).collect();
            let mut r = Registro::con_moduli(&config, &moduli);
            di_tono(&mut r, ospite.id, Tono::Guarda);
            r.usa_prestito(decidi_prestito(&r));
            let primo = |r: &Registro| dividi_orologio(r).compatti.first().cloned().expect("chi ha ceduto");
            let c = primo(&r);
            assert_eq!((c.id, c.nome_breve.as_str(), c.valore.as_str(), c.narratore.as_str()), (cede.id, nome, "tornerà qui", testo));
            assert_eq!(dividi_orologio(&r).compatti.len(), 1, "l'ospite non è un compatto");
            di_tono(&mut r, cede.id, Tono::Guarda);
            let c = primo(&r);
            assert_eq!((c.valore.as_str(), c.tono, c.narratore.as_str()), ("Guarda", Tono::Guarda, detto));
        }
        // Con altri tre che hanno da dire, uno non ci sta.
        let toni = [(4, Tono::Attivo), (5, Tono::Attivo), (6, Tono::Fatto), (7, Tono::Guarda)];
        let d = dividi_orologio(&aperto(8, &[], &toni));
        assert_eq!(d.compatti.iter().map(|c| c.id).collect::<Vec<_>>(), ["prova4", "prova5", "prova6"]);
        assert_eq!(d.altri, 1);
        // Anche se la voce che ti aspetta è sua.
        let mut r = aperto(6, &[], &[(5, Tono::Guarda)]);
        r.livelli_voci(&[("prova4", Livello::Bloccante)]);
        r.modulo_della_voce(Some("prova4"));
        assert_eq!(dividi_orologio(&r).compatti.iter().map(|c| c.id).collect::<Vec<_>>(), ["prova4"]);
    }

    /// Un modulo spento o un ordine nuovo chiudono il prestito se tolgono l'ospite, chi ha ceduto o il suo
    /// quarto posto; se no resta. Ciò che è già stato guardato non si dimentica.
    #[test]
    fn prestito_e_registro_rifatto() {
        let config = |ids: &[&str]| -> Vec<ConfigModulo> {
            ids.iter().map(|id| ConfigModulo { id: (*id).into(), fissato: true, attivo: true, extra: Extra::new() }).collect()
        };
        for (ordine, resta) in [
            (["prova1", "prova2", "prova3", "prova4", "prova6", "prova5"], true),
            (["prova3", "prova2", "prova1", "prova4", "prova5", "prova6"], true),
            (["prova1", "prova2", "prova3", "prova5", "prova4", "prova6"], false),
            (["prova1", "prova2", "prova3", "prova6", "prova4", "prova5"], false),
            (["prova1", "prova2", "prova4", "prova3", "prova5", "prova6"], false),
        ] {
            let mut r = aperto(6, &[], &[(5, Tono::Guarda)]);
            r.ricostruisci(&config(&ordine));
            assert_eq!(r.prestito().is_some(), resta, "{ordine:?}");
        }
        let mut r = registro_di_prova(6, &[], &[(5, Tono::Guarda)]);
        r.visto("prova6");
        r.ricostruisci(&config(&["prova2", "prova1"]));
        assert_eq!(ospite(&r), None, "già guardato");
    }

    /// L'ordine di Tab dell'Orologio (spec §5.9): tessere (nell'ordine dei posti, corpo → azione)
    /// → compatti → «Tutte le app» → schede. Le carte che non sono tessere non sono tappe.
    #[test]
    fn tab_dell_orologio_coi_compatti() {
        let c = Composizione {
            azioni: vec![true, false, false, true, true, false],
            schede: 7,
            volume: false,
            tessere: Some(vec![0, 2, 3, 4]),
            compatti: 2,
            tutte: true,
            in_attesa: true,
            ..Composizione::default()
        };
        let mut atteso = vec![ID_IN_ATTESA, 0, 1, 4, 6, 7, 8, 9, 350, 351, 360];
        atteso.extend(200..207);
        atteso.extend([300, 320]);
        assert_eq!(ordine_tab(&c), atteso);
        // Senza compatti né «Tutte le app» (4 moduli): come prima.
        let quattro = Composizione { azioni: vec![true; 4], schede: 5, tessere: Some(vec![0, 1, 2, 3]), ..Composizione::default() };
        let griglia = Composizione { tessere: None, ..quattro.clone() };
        assert_eq!(ordine_tab(&quattro), ordine_tab(&griglia));
        // I compatti sono al più tre; le costanti sono quelle della spec.
        assert!(!ordine_tab(&Composizione { compatti: 5, ..c }).contains(&353));
        assert_eq!((ID_COMPATTO, ID_TUTTE, COMPATTI), (350, 360, 3));
    }

    /// F6: «in prestito» viene dopo il corpo e l'azione dell'ospite, prima dei compatti. Le frecce: ← e ↓ alla
    /// sua tessera, ↑ alla voce; → non c'è (i compatti sono sopra).
    #[test]
    fn tab_passa_dal_prestito() {
        let c = Composizione {
            azioni: vec![true, false, false, true, true, true],
            schede: 0,
            tessere: Some(vec![0, 1, 2, 5]),
            ospite: Some(5),
            compatti: 1,
            tutte: true,
            ..Composizione::default()
        };
        assert_eq!(ordine_tab(&c), [0, 1, 2, 4, 10, 11, PRESTITO, 350, 360, 300, 320]);
        let mut senza_azione = c.clone();
        senza_azione.azioni[5] = false;
        assert_eq!(ordine_tab(&senza_azione)[4..6], [10, PRESTITO]);
        assert!(!ordine_tab(&Composizione { ospite: None, ..c.clone() }).contains(&PRESTITO));
        assert!(!ordine_tab(&Composizione { tessere: None, ospite: None, ..c.clone() }).contains(&PRESTITO));
        let da_li = |c: &Composizione, gesto| naviga(c, PRESTITO, gesto).map(|s| s.fuoco);
        assert_eq!((da_li(&c, Gesto::Sinistra), da_li(&c, Gesto::Giu)), (Some(11), Some(10)));
        assert_eq!((da_li(&c, Gesto::Destra), da_li(&c, Gesto::Su)), (None, None));
        assert_eq!(da_li(&Composizione { voce: true, ..c }, Gesto::Su), Some(-1));
    }
}
