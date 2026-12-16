//! La barra delle schede della cornice (ridisegno F1, Task 6): dove sta ogni scheda e come la
//! legge Narrator. Funzioni pure: le scrive nel pannello `Ponte::scrivi_schede`.
//!
//! La Panoramica a griglia (Task 8): i bersagli del fuoco da tastiera sono numeri fissi (le
//! stesse costanti stanno in `ui/guscio/panoramica.slint`, un test le confronta) e l'ordine di Tab
//! lo decide `ordine_tab` da ciò che c'è adesso (`Composizione`).
//!
//! L'Orologio (Task 9) usa gli stessi posti e lo stesso ordine: la modalità (`ModoPanoramica`) e
//! il testo della fascia (`fascia`) sono qui. Oltre 4 moduli (G0.3) `dividi_orologio` decide chi ha
//! la tessera e chi va nei compatti della fascia, con «+N» e «Tutte le app».

use super::misura::{larghezza, Stile};
use super::registro::Registro;
use super::Tono;
use crate::attenzione::Livello;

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
/// I posti delle carte: la carta k è `2k`, il suo bottone d'azione `2k + 1` (con 8 posti: 0…15).
/// Le carte stanno 4 per riga (`PER_RIGA`), in una o due righe (`righe`).
pub const POSTI: usize = 8;
pub const PER_RIGA: usize = 4;
/// I compatti della fascia dell'Orologio (G0.3): il compatto i è `ID_COMPATTO + i` (i da 0 a
/// `COMPATTI - 1`), «Tutte le app» è `ID_TUTTE`.
pub const ID_COMPATTO: i32 = 350;
pub const ID_TUTTE: i32 = 360;
/// I posti fissi dei compatti nella fascia (spec §5.5).
pub const COMPATTI: usize = 3;

/// Ciò che la Panoramica mostra adesso, per l'ordine di Tab: la voce che ti aspetta (coi suoi
/// pulsanti), il suo «+N», «Non disturbare ×» e «N in attesa ›» della riga alta, quali carte hanno l'azione, quante
/// schede ha la barra e se c'è il volume.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Composizione {
    pub voce: bool,
    pub altre: bool,
    pub in_attesa: bool,
    pub non_disturbare: bool,
    pub azioni: Vec<bool>,
    pub schede: usize,
    pub volume: bool,
    /// Solo nell'Orologio (G0.3): le tessere, come indici in `azioni` nell'ordine dei posti
    /// (`None`: la Griglia, dove le carte sono le prime `POSTI`).
    pub tessere: Option<Vec<usize>>,
    /// Quanti compatti mostra la fascia (al più `COMPATTI`) e se c'è «Tutte le app».
    pub compatti: usize,
    pub tutte: bool,
}

/// L'ordine di Tab della Panoramica: voce («Nega» → «Consenti» → «+N»), «Non disturbare ×» (se c'è,
/// prima di «N in attesa ›» come nella riga alta), «N in attesa ›» (spec
/// §5.9, C11: la riga alta in cima, prima delle carte), carte (corpo → azione, solo se c'è),
/// schede, ricerca, volume (se c'è), «⋯». Le carte coperte dalla voce (`coperta`: la prima riga
/// con 5+ moduli) non sono tappe finché la voce si vede. Nell'Orologio (G0.3) le carte sono le
/// tessere, e dopo di loro vengono i compatti e «Tutte le app».
pub fn ordine_tab(c: &Composizione) -> Vec<i32> {
    let mut ordine = Vec::new();
    if c.voce {
        ordine.extend([ID_NEGA, ID_CONSENTI]);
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
    let moduli = c.azioni.len().min(POSTI);
    // Le carte: nella Griglia le prime `POSTI` meno le coperte, nell'Orologio le tessere (la voce
    // non ne copre nessuna).
    let carte: Vec<usize> = match &c.tessere {
        None => (0..moduli).filter(|&k| !coperta(k, moduli, c.voce)).collect(),
        Some(tessere) => tessere.iter().copied().filter(|&k| k < c.azioni.len()).take(PER_RIGA).collect(),
    };
    for k in carte {
        let azione = c.azioni[k];
        let k = k as i32;
        ordine.push(2 * k);
        if azione {
            ordine.push(2 * k + 1);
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

/// La carta k è coperta dalla voce che ti aspetta (spec §5.5): con 5+ moduli la voce sta sulla
/// prima riga, alta come una carta, finché non rispondi. Coperta, la carta dice «Aspetta» e non
/// è una tappa di Tab; nessuna carta si sposta. Con al più 4 moduli la voce sta al posto
/// dell'orologio e non copre nulla.
pub fn coperta(k: usize, moduli: usize, voce: bool) -> bool {
    voce && righe(moduli) == 2 && k < PER_RIGA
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
/// più `COMPATTI`), quanti altri moduli hanno qualcosa da dire ma non ci stanno («+N») e se c'è
/// «Tutte le app» (più moduli dei posti delle tessere).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DivisioneOrologio {
    pub tessere: Vec<&'static str>,
    pub compatti: Vec<Compatto>,
    pub altri: usize,
    pub tutte: bool,
}

/// Tessere = i primi 4 fissati nell'ordine; compatti = gli altri con un tono che non è Calmo né
/// Vuoto (tranne il modulo della voce mostrata), al più 3,
/// nell'ordine; `altri` = quanti ne restano con qualcosa da dire; `tutte` = vero con più di 4 moduli.
/// Fuori dalle tessere un modulo «ha qualcosa da dire» con ogni tono tranne calmo e vuoto (al
/// lavoro, fatto, guarda, errore, aspetta e anche fermo: non raggiungibile è una notizia). Il
/// modulo della voce che ti aspetta già mostrata (`Registro::modulo_voce`) non dà anche un
/// compatto: niente doppione. Nessuna rotazione e nessun ordine per urgenza: i compatti seguono
/// l'ordine dell'utente.
pub fn dividi_orologio(registro: &Registro) -> DivisioneOrologio {
    let ordine = registro.ordine();
    let n = ordine.len();
    let tessere: Vec<&'static str> =
        ordine.iter().map(|m| m.id).filter(|id| registro.fissato(id)).take(PER_RIGA).collect();
    let da_dire: Vec<(usize, Tono)> = ordine
        .iter()
        .enumerate()
        .filter(|(_, m)| !tessere.contains(&m.id) && registro.modulo_voce() != Some(m.id))
        .map(|(i, m)| (i, registro.tono_effettivo(m.id)))
        .filter(|(_, tono)| !matches!(tono, Tono::Calmo | Tono::Vuoto))
        .collect();
    let compatti = da_dire
        .iter()
        .take(COMPATTI)
        .map(|&(i, tono)| {
            let m = ordine[i];
            Compatto {
                id: m.id,
                nome_breve: m.nome_breve.to_owned(),
                valore: tono.parola().to_owned(),
                tono,
                narratore: format!("{}, {}, modulo {} di {n}", m.nome, tono.per_narrator(), i + 1),
            }
        })
        .collect();
    DivisioneOrologio { tessere, compatti, altri: da_dire.len().saturating_sub(COMPATTI), tutte: n > PER_RIGA }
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

/// Una scheda inattiva: solo l'icona, in un cerchio di 36.
const INATTIVA: f32 = 36.0;
/// La scheda attiva: margine sinistro, icona, spazio fra icona e nome, (nome), margine destro.
const MARGINE_SINISTRO: f32 = 12.0;
const ICONA: f32 = 18.0;
const SPAZIO_ICONA: f32 = 8.0;
const MARGINE_DESTRO: f32 = 14.0;
/// Dopo la Panoramica: il divisore (1) e i suoi margini (12 in tutto).
const DIVISORE: f32 = 1.0 + 12.0;
/// Spazio fra due schede.
const PASSO: f32 = 2.0;

/// `(x, larghezza)` di ogni scheda: inattiva 36; attiva 12 + 18 + 8 + nome + 14, col nome misurato
/// coi caratteri incorporati (`Stile::Etichetta`, lo stesso stile con cui Slint lo disegna) e
/// arrotondato in su al pixel. Dopo la prima (la Panoramica) c'è il divisore. `attiva` fuori
/// dall'elenco (una vista che non è una scheda): tutte inattive. I nomi arrivano già maiuscoli.
pub fn geometria_schede(nomi: &[&str], attiva: usize) -> Vec<(f32, f32)> {
    let mut x = 0.0;
    nomi.iter()
        .enumerate()
        .map(|(i, nome)| {
            if i == 1 {
                x += DIVISORE;
            }
            let w = if i == attiva {
                MARGINE_SINISTRO + ICONA + SPAZIO_ICONA + larghezza(nome, Stile::Etichetta).ceil() + MARGINE_DESTRO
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
        let g = geometria_schede(&NOMI, 0);
        assert_eq!(g.len(), 5);
        assert!(g[0].1 > INATTIVA, "la Panoramica attiva è larga col nome: {g:?}");
        assert!(g[1..].iter().all(|&(_, w)| w == INATTIVA), "{g:?}");
        assert_eq!(g[0].0, 0.0);
        assert_eq!(g[1].0, g[0].1 + PASSO + DIVISORE, "divisore dopo la Panoramica");
        senza_sovrapposizioni(&g);

        let g = geometria_schede(&NOMI, 2);
        assert!(g[2].1 > INATTIVA, "la terza (Casa) larga: {g:?}");
        assert_eq!(g[0].1, INATTIVA, "la Panoramica torna a 36");
        assert_eq!(g[1].1, INATTIVA);
        senza_sovrapposizioni(&g);
        // Larghezza della scheda attiva: 12 + 18 + 8 + nome + 14, col nome misurato.
        let nome = larghezza("CASA", Stile::Etichetta).ceil();
        assert_eq!(g[2].1, 12.0 + 18.0 + 8.0 + nome + 14.0);

        // Una vista che non è una scheda: tutte inattive.
        assert!(geometria_schede(&NOMI, 9).iter().all(|&(_, w)| w == INATTIVA));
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
        // Le carte oltre i posti non esistono.
        let nove = Composizione { azioni: vec![true; 9], ..Composizione::default() };
        assert!(!ordine_tab(&nove).contains(&16), "nessun posto 8");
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
}
