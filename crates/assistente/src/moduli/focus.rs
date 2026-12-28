//! Il Focus (G2, spec Focus + Musica §7): modalità, regole, tempo della corsa, testi ed effetti
//! dovuti, come funzioni pure. Niente ponte e niente sistema (G2.3 lo collega); di Slint solo le
//! righe dell'elenco della pagina (`RigaModuloUi`, come `pagina_agenti`).
//!
//! Il Focus conta col **tempo di muro** (D2): la fine è in millisecondi Unix, così la corsa
//! sopravvive al riavvio e alla sospensione del PC; l'ora locale serve per «fino alle 7:00» e per
//! i testi. L'orologio entra sempre come argomento (`Adesso`): nessuna funzione lo legge.

use super::misura::{accorcia, Stile, MARGINE, SPAZIO_R1};
use super::{riga, Azione, Riassunto, Tono, R1};
use crate::arbitro::{Attivita, Fatto, Rovescia};
use casa_core::config::{conserva_sconosciute, ConfigCorsa, ConfigFocus, ConfigModalita};
use chrono::{NaiveDateTime, NaiveTime, TimeDelta, Timelike};
use std::time::{Duration, Instant};

/// Le azioni del Focus (carta e pagina): `id` che il modulo ritraduce.
pub const AVVIA: &str = "focus.avvia";
pub const FERMA: &str = "focus.ferma";
pub const PAUSA: &str = "focus.pausa";
pub const RIPRENDI: &str = "focus.riprendi";
pub const PIU_CINQUE: &str = "focus.piu5";
pub const SCEGLI: &str = "focus.scegli";
/// Un interruttore della pagina: la riga dice quale, `"blocca"`, `"solo_claude"` o `"musica"`.
pub const INTERRUTTORE: &str = "focus.interruttore";

/// I minuti di una corsa, come TwoCode (D8): da 5 a 600, a passi di 5.
pub const MINUTI_MIN: u32 = 5;
pub const MINUTI_MAX: u32 = 600;
pub const PASSO_MINUTI: u32 = 5;
/// L'ora di fine del Sonno, in minuti dalla mezzanotte: a passi di 30, da 0:00 a 23:30 (D8).
pub const PASSO_FINE_MIN: u32 = 30;
const FINE_MAX: u32 = 24 * 60 - PASSO_FINE_MIN;

/// Una corsa non dura mai più di 34 h (D7): le 24 h del Sonno più i 600 minuti massimi. Oltre,
/// l'orologio è stato spostato o il file manomesso; «+5 min» non lo supera mai.
pub const TETTO_MS: i64 = 34 * 3_600_000;

const MIN_MS: i64 = 60_000;

/// Le quattro modalità (spec §7.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Modalita {
    Lavoro,
    Studio,
    Sonno,
    Gioco,
}

impl Modalita {
    /// Nell'ordine dell'elenco della pagina.
    pub const TUTTE: [Modalita; 4] = [Modalita::Lavoro, Modalita::Studio, Modalita::Sonno, Modalita::Gioco];

    /// L'identificativo fisso (configurazione, azioni).
    pub fn id(self) -> &'static str {
        match self {
            Modalita::Lavoro => "lavoro",
            Modalita::Studio => "studio",
            Modalita::Sonno => "sonno",
            Modalita::Gioco => "gioco",
        }
    }

    pub fn nome(self) -> &'static str {
        match self {
            Modalita::Lavoro => "Lavoro",
            Modalita::Studio => "Studio",
            Modalita::Sonno => "Sonno",
            Modalita::Gioco => "Gioco",
        }
    }

    /// La modalità di un id (solo quelli esatti di `id`); `None` per tutto il resto.
    pub fn da_id(id: &str) -> Option<Modalita> {
        Modalita::TUTTE.into_iter().find(|m| m.id() == id)
    }
}

/// Quanto dura una corsa: minuti, oppure (il Sonno) fino a un'ora del giorno, in minuti da 0:00.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Durata {
    Minuti(u32),
    FinoAlle(u32),
}

/// Le regole di una modalità: quanto dura e cosa accende (spec §7.1). `musica`: la musica resta
/// accesa (falso = la si mette in pausa all'avvio); `nascondi`: la pillola si ritira (il Gioco).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Regole {
    pub durata: Durata,
    pub blocca: bool,
    pub solo_claude: bool,
    pub musica: bool,
    pub nascondi: bool,
}

/// Le regole di serie, dalla tabella di spec §7.1.
pub fn predefinite(m: Modalita) -> Regole {
    let base = Regole { durata: Durata::Minuti(50), blocca: true, solo_claude: true, musica: true, nascondi: false };
    match m {
        Modalita::Lavoro => base,
        Modalita::Studio => Regole { durata: Durata::Minuti(25), ..base },
        Modalita::Sonno => Regole { durata: Durata::FinoAlle(7 * 60), blocca: false, musica: false, ..base },
        Modalita::Gioco => Regole { durata: Durata::Minuti(120), blocca: false, nascondi: true, ..base },
    }
}

/// Il tempo di una corsa: scorre fino a `fine_ms` (ms Unix), o è fermo con `rimasto_ms`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tempo {
    Corre { fine_ms: i64 },
    Pausa { rimasto_ms: i64 },
}

/// Una corsa del Focus. `durata_ms`: quanto dura in tutto (cresce con «+5 min»), per il fatto.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Corsa {
    pub modalita: Modalita,
    pub regole: Regole,
    pub tempo: Tempo,
    pub durata_ms: i64,
}

/// L'ora di adesso: ms Unix veri e ora locale.
///
/// `scarto`: minuti a est del tempo universale **in quell'ora locale** (C33). In produzione
/// `|l| Local.offset_from_local_datetime(&l).earliest().map_or(<scarto di adesso>, |o| o.local_minus_utc() / 60)`
/// (una chiusura senza catture, quindi un `fn`); nei test un `fn` finto, anche col salto del cambio d'ora.
/// Niente `PartialEq` (confronto di puntatori a funzione): i test confrontano i campi.
#[derive(Debug, Clone, Copy)]
pub struct Adesso {
    pub unix_ms: i64,
    pub locale: NaiveDateTime,
    pub scarto: fn(NaiveDateTime) -> i32,
}

/// Un sito (o app) che distrae, per «Blocca…» e per il guardiano (G3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sito {
    pub id: &'static str,
    pub nome: &'static str,
}

/// I siti e le app di spec §8.1: l'**unico** elenco, che il guardiano riusa in G3.1 (C19).
pub const SITI: [Sito; 9] = [
    Sito { id: "youtube", nome: "YouTube" },
    Sito { id: "tiktok", nome: "TikTok" },
    Sito { id: "instagram", nome: "Instagram" },
    Sito { id: "x", nome: "X" },
    Sito { id: "reddit", nome: "Reddit" },
    Sito { id: "facebook", nome: "Facebook" },
    Sito { id: "netflix", nome: "Netflix" },
    Sito { id: "twitch", nome: "Twitch" },
    Sito { id: "discord", nome: "Discord" },
];

/// I siti accesi in «Blocca…» dalla configurazione del guardiano, nell'ordine di `SITI`: `None` =
/// tutti; gli id si confrontano senza badare alle maiuscole e quelli sconosciuti si ignorano
/// (T11). Lo usano il guardiano (G3.1) e la pagina (G3.3).
pub fn siti_accesi(scelti: Option<&[String]>) -> impl Iterator<Item = &'static Sito> + '_ {
    SITI.iter().filter(move |s| scelti.is_none_or(|l| l.iter().any(|x| x.eq_ignore_ascii_case(s.id))))
}

/// Minuti di una regola riportati nei limiti (configurazione manomessa, T11).
fn minuti_nei_limiti(n: u32) -> u32 {
    n.clamp(MINUTI_MIN, MINUTI_MAX)
}

/// L'ora locale di un'ora di fine `FinoAlle`, strettamente dopo `dopo`.
fn prossima(fine_min: u32, dopo: NaiveDateTime) -> NaiveDateTime {
    let m = fine_min.min(FINE_MAX);
    let ora = NaiveTime::from_hms_opt(m / 60, m % 60, 0).unwrap_or(NaiveTime::MIN);
    let oggi = dopo.date().and_time(ora);
    if oggi > dopo { oggi } else { oggi + TimeDelta::days(1) }
}

/// Avvia una corsa. A minuti: la fine è adesso + i minuti. Il Sonno: la fine è la prossima
/// `FinoAlle` strettamente dopo l'ora locale (`T`), convertita in ms veri con lo scarto **in
/// quell'ora** (`fine_ms = T − scarto(T)`), così la notte del cambio d'ora finisce alle 7:00 locali
/// (C33). La durata resta comunque fra 0 e `TETTO_MS`.
pub fn avvia(m: Modalita, r: Regole, adesso: Adesso) -> Corsa {
    let durata_ms = match r.durata {
        Durata::Minuti(n) => minuti_nei_limiti(n) as i64 * MIN_MS,
        Durata::FinoAlle(fine) => {
            let t = prossima(fine, adesso.locale);
            let fine_ms = t.and_utc().timestamp_millis() - (adesso.scarto)(t) as i64 * MIN_MS;
            fine_ms.saturating_sub(adesso.unix_ms)
        }
    }
    .clamp(0, TETTO_MS);
    Corsa { modalita: m, regole: r, tempo: Tempo::Corre { fine_ms: adesso.unix_ms.saturating_add(durata_ms) }, durata_ms }
}

/// Quanto resta, mai meno di zero.
pub fn rimasto_ms(c: &Corsa, adesso_ms: i64) -> i64 {
    match c.tempo {
        Tempo::Corre { fine_ms } => fine_ms.saturating_sub(adesso_ms),
        Tempo::Pausa { rimasto_ms } => rimasto_ms,
    }
    .max(0)
}

/// La corsa che scorre è arrivata alla fine (una in pausa non finisce mai da sola).
pub fn finita(c: &Corsa, adesso_ms: i64) -> bool {
    matches!(c.tempo, Tempo::Corre { .. }) && rimasto_ms(c, adesso_ms) == 0
}

/// Ferma il tempo; una corsa già in pausa resta com'è.
pub fn pausa(c: Corsa, adesso_ms: i64) -> Corsa {
    match c.tempo {
        Tempo::Corre { .. } => Corsa { tempo: Tempo::Pausa { rimasto_ms: rimasto_ms(&c, adesso_ms) }, ..c },
        Tempo::Pausa { .. } => c,
    }
}

/// Riparte da dove era ferma; una corsa che scorre resta com'è.
pub fn riprendi(c: Corsa, adesso_ms: i64) -> Corsa {
    match c.tempo {
        Tempo::Pausa { rimasto_ms } => Corsa { tempo: Tempo::Corre { fine_ms: adesso_ms.saturating_add(rimasto_ms.max(0)) }, ..c },
        Tempo::Corre { .. } => c,
    }
}

/// «+5 min», anche in pausa: il rimasto cresce di 5 minuti, mai oltre `TETTO_MS`; la durata della
/// corsa cresce di quanto si è aggiunto davvero.
pub fn piu_cinque(c: Corsa, adesso_ms: i64) -> Corsa {
    let prima = rimasto_ms(&c, adesso_ms);
    let dopo = prima.saturating_add(PASSO_MINUTI as i64 * MIN_MS).min(TETTO_MS).max(prima);
    let tempo = match c.tempo {
        Tempo::Corre { .. } => Tempo::Corre { fine_ms: adesso_ms.saturating_add(dopo) },
        Tempo::Pausa { .. } => Tempo::Pausa { rimasto_ms: dopo },
    };
    Corsa { tempo, durata_ms: c.durata_ms.saturating_add(dopo - prima), ..c }
}

/// La rotella sul tempo (D8): ±5 minuti a scatto entro 5–600; per il Sonno l'ora di fine ±30
/// minuti a scatto, da 0:00 a 23:30. Il resto delle regole non cambia.
pub fn ruota(r: Regole, scatti: i32) -> Regole {
    let sposta = |da: u32, passo: u32, min: u32, max: u32| -> u32 {
        (da as i64 + scatti as i64 * passo as i64).clamp(min as i64, max as i64) as u32
    };
    let durata = match r.durata {
        Durata::Minuti(n) => Durata::Minuti(sposta(n, PASSO_MINUTI, MINUTI_MIN, MINUTI_MAX)),
        Durata::FinoAlle(m) => Durata::FinoAlle(sposta(m, PASSO_FINE_MIN, 0, FINE_MAX)),
    };
    Regole { durata, ..r }
}

/// Il tempo che resta come lo scrive la pillola e la pagina («42:10», «1:05:00»): lo stesso testo
/// di `claude::durata_breve` (C3).
pub fn tempo_testo(ms: i64) -> String {
    crate::claude::durata_breve(Duration::from_millis(ms.max(0) as u64))
}

/// «7:00», «15:42»: l'ora senza zero davanti.
fn ora_testo(minuti: u32) -> String {
    format!("{}:{:02}", minuti / 60, minuti % 60)
}

/// L'ora locale della fine, «15:42». Dalla fine vera (`fine_ms`, o adesso + rimasto in pausa) col
/// suo scarto, stimato all'ora locale `adesso + rimasto`: così anche la notte del cambio d'ora il
/// Sonno dice «7:00» (C33), e il testo non dipende dai secondi di adesso.
pub fn ora_di_fine(c: &Corsa, adesso: Adesso) -> String {
    // Mai oltre il tetto e mai con un'addizione che può uscire dall'intervallo di chrono (che
    // andrebbe in panico): una fine assurda da un file manomesso (T11) ripiega su «adesso».
    let rimasto = rimasto_ms(c, adesso.unix_ms).min(TETTO_MS);
    let fine_ms = adesso.unix_ms.saturating_add(rimasto);
    let stima = TimeDelta::try_milliseconds(rimasto).and_then(|d| adesso.locale.checked_add_signed(d)).unwrap_or(adesso.locale);
    let locale_ms = fine_ms.saturating_add((adesso.scarto)(stima) as i64 * MIN_MS);
    let fine = chrono::DateTime::from_timestamp_millis(locale_ms).map_or(stima, |d| d.naive_utc());
    ora_testo(fine.hour() * 60 + fine.minute())
}

/// Ciò che una modalità accende (spec §7.3, D5): Non disturbare interno di isola, pausa della
/// musica, ritirata della pillola, guardiano.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Effetti {
    pub solo_claude: bool,
    pub pausa_musica: bool,
    pub ritirata: bool,
    pub guardiano: bool,
}

/// Gli effetti dovuti per le regole: fuori da Windows niente pausa della musica né guardiano
/// (spec §7.5).
pub fn effetti(r: &Regole, windows: bool) -> Effetti {
    Effetti { solo_claude: r.solo_claude, pausa_musica: windows && !r.musica, ritirata: r.nascondi, guardiano: windows && r.blocca }
}

/// Quanto resta in pausa, per eccesso (con del tempo che resta mai «0 min»): «42 min»; da 1000
/// minuti in su (solo dopo molti «+5 min», fino al tetto di 34 h) le ore, «17 h», perché «2040 min»
/// non sta nella riga.
fn rimasto_testo(ms: i64) -> String {
    let minuti = (ms.clamp(0, TETTO_MS) + MIN_MS - 1) / MIN_MS;
    if minuti < 1000 { format!("{minuti} min") } else { format!("{} h", (minuti + 59) / 60) }
}

/// La durata scelta da fermo: «50 min» o «alle 7:00».
fn durata_testo(d: Durata) -> String {
    match d {
        Durata::Minuti(n) => format!("{} min", minuti_nei_limiti(n)),
        Durata::FinoAlle(m) => format!("alle {}", ora_testo(m.min(FINE_MAX))),
    }
}

/// La carta del Focus (D9). Fermo: «Pronto», «Lavoro · 50 min», calma, «Avvia». In corsa: la
/// modalità, «fino alle 15:42», al lavoro, «Ferma». In pausa: la modalità, «In pausa · 42 min»,
/// calma, «Ferma». Nessun testo conta i secondi (la carta non ha cronometro): in corsa cambia solo
/// con «+5 min» o con la pausa. `scelta` e `regole` valgono solo da fermo.
pub fn riassunto(scelta: Modalita, regole: &Regole, corsa: Option<&Corsa>, adesso: Adesso) -> Riassunto {
    let ferma = || Azione { id: FERMA, testo: "Ferma".into(), icona: "square", delicata: false };
    let (tono, titolo, sec, fatto, azione) = match corsa {
        None => (
            Tono::Calmo,
            "Pronto".to_owned(),
            format!("{} · {}", scelta.nome(), durata_testo(regole.durata)),
            "Focus pronto".to_owned(),
            Azione { id: AVVIA, testo: "Avvia".into(), icona: "play", delicata: false },
        ),
        Some(c) => {
            let nome = c.modalita.nome();
            match c.tempo {
                Tempo::Corre { .. } => {
                    let fine = ora_di_fine(c, adesso);
                    (Tono::Attivo, nome.to_owned(), format!("fino alle {fine}"), format!("{nome} fino alle {fine}"), ferma())
                }
                Tempo::Pausa { rimasto_ms } => (
                    Tono::Calmo,
                    nome.to_owned(),
                    format!("In pausa · {}", rimasto_testo(rimasto_ms)),
                    format!("{nome} in pausa"),
                    ferma(),
                ),
            }
        }
    };
    // Testi brevi e fissi: ci stanno già (lo provano i test); `accorcia` e `riga` sono la rete. Se
    // il titolo si accorciasse, Narrator lo legge intero.
    let corto = accorcia(&titolo, Stile::Titolo, super::massimo(true));
    let titolo_intero = (corto != titolo).then_some(titolo);
    Riassunto {
        tono,
        titolo: corto,
        titolo_intero,
        titolo_numerico: false,
        sec: riga(&sec, true),
        sec_intera: sec,
        azione: Some(azione),
        r1: R1 { fatto: accorcia(&fatto, Stile::Titolo, SPAZIO_R1 - MARGINE), valore: String::new() },
        misura: None,
    }
}

/// L'attività della pillola (D4, D9): `nome` = modalità, `resto` vuoto in corsa e «in pausa» in
/// pausa; il conto alla rovescia in `rovescia` (`Fino` l'istante della fine, `Fermo` quanto resta).
/// Senza corsa, o con la corsa finita (al suo posto il fatto), nessuna attività.
pub fn attivita(corsa: Option<&Corsa>, adesso: Adesso, ora: Instant) -> Option<Attivita> {
    let c = corsa?;
    if finita(c, adesso.unix_ms) {
        return None;
    }
    // Mai oltre il tetto: `Instant + Duration` va in panico se esce dall'intervallo (T11).
    let rimasto = Duration::from_millis(rimasto_ms(c, adesso.unix_ms).min(TETTO_MS) as u64);
    let trascorso = Duration::from_millis(c.durata_ms.max(0) as u64).saturating_sub(rimasto);
    let (resto, rovescia) = match c.tempo {
        Tempo::Corre { .. } => (String::new(), Rovescia::Fino(ora + rimasto)),
        Tempo::Pausa { .. } => ("in pausa".to_owned(), Rovescia::Fermo(rimasto)),
    };
    Some(Attivita {
        modulo: "focus",
        id: "focus".into(),
        nome: c.modalita.nome().into(),
        resto,
        dal: None,
        iniziata: ora.checked_sub(trascorso).unwrap_or(ora),
        copertina: false,
        rovescia: Some(rovescia),
    })
}

/// «Focus finito» (D12): solo alla fine naturale, con la modalità e la durata della corsa.
pub fn fatto(c: &Corsa, finito: Instant) -> Fatto {
    Fatto {
        modulo: "focus",
        id: "focus".into(),
        nome: "Focus finito".into(),
        resto: c.modalita.nome().into(),
        durata: Some(Duration::from_millis(c.durata_ms.max(0) as u64)),
        finito,
        visto_alle: None,
    }
}

/// La riga «Blocca…» (D9): i primi due nomi della lista accesa e «+N» per gli altri; con la lista
/// vuota «Blocca le distrazioni».
pub fn sito_riassunto(nomi: &[&str]) -> String {
    match nomi {
        [] => "Blocca le distrazioni".into(),
        [a] => format!("Blocca {a}"),
        [a, b] => format!("Blocca {a}, {b}"),
        [a, b, altri @ ..] => format!("Blocca {a}, {b} +{}", altri.len()),
    }
}

/// Gli id delle righe-interruttore del dettaglio (`focus.interruttore <id>`).
pub const BLOCCA: &str = "blocca";
pub const SOLO_CLAUDE: &str = "solo_claude";
pub const MUSICA: &str = "musica";

/// Il dettaglio della pagina Focus (G2.5, D10): il tempo grande, la riga sotto, fino a tre
/// pulsanti `(id, testo, primario)` e fino a tre righe-interruttore `(id, icona, testo, acceso,
/// attivo)`, la nota e il piede (C20: vuoto in G2, la riga dei conteggi in G3.3).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DettaglioFocus {
    pub valore: String,
    pub narratore_valore: String,
    pub sotto: String,
    pub ruotabile: bool,
    pub pulsanti: Vec<(&'static str, String, bool)>,
    pub interruttori: Vec<(&'static str, &'static str, String, bool, bool)>,
    pub nota: String,
    pub piede: String,
}

/// Le quattro righe dell'elenco (id = `Modalita::id`), calme; la modalità che corre è al lavoro
/// («In corso»), in pausa calma («In pausa»). Narrator: il nome e lo stato, mai i secondi.
pub fn righe_pagina(corsa: Option<&Corsa>) -> Vec<crate::RigaModuloUi> {
    Modalita::TUTTE
        .iter()
        .map(|&m| {
            let (tono, cosa) = match corsa {
                Some(c) if c.modalita == m => match c.tempo {
                    Tempo::Corre { .. } => (Tono::Attivo, "In corso"),
                    Tempo::Pausa { .. } => (Tono::Calmo, "In pausa"),
                },
                _ => (Tono::Calmo, ""),
            };
            let narratore = [m.nome().to_owned(), cosa.to_lowercase()].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(", ");
            crate::RigaModuloUi {
                id: m.id().into(),
                tono: super::registro::tono_ui(tono),
                parola: tono.parola().into(),
                nome: m.nome().into(),
                cosa: cosa.into(),
                narratore: narratore.into(),
                attesa: -1,
                ..Default::default()
            }
        })
        .collect()
}

/// Il dettaglio (D8, D9, D10). Da fermo vale la modalità scelta con le sue regole: il tempo si
/// cambia (spinbox), «Avvia», gli interruttori si azionano. In corsa valgono la corsa e le sue
/// regole: quanto resta, «fino alle 15:42», «Pausa»/«Riprendi», «+5 min», «Ferma»; gli interruttori
/// si vedono ma non si azionano. Fuori da Windows niente «Blocca…» né musica (D11). `siti`: i nomi
/// della lista accesa; `conteggi` (fermate, indietro, comunque di oggi, G3.3) danno il piede, e
/// sono `None` fuori da Windows.
pub fn dettaglio(
    scelta: Modalita,
    r: &Regole,
    corsa: Option<&Corsa>,
    adesso: Adesso,
    windows: bool,
    siti: &[&str],
    conteggi: Option<(u32, u32, u32)>,
) -> DettaglioFocus {
    let (modalita, regole) = corsa.map_or((scelta, *r), |c| (c.modalita, c.regole));
    let nome = modalita.nome();
    let (valore, narratore_valore, sotto, pulsanti) = match corsa {
        None => {
            let (valore, detto, sotto) = match regole.durata {
                Durata::Minuti(n) => {
                    let n = minuti_nei_limiti(n);
                    (tempo_testo(n as i64 * MIN_MS), format!("{n} minuti"), "durata")
                }
                Durata::FinoAlle(m) => {
                    let ora = ora_testo(m.min(FINE_MAX));
                    (ora.clone(), format!("fino alle {ora}"), "ora di fine")
                }
            };
            (valore, format!("{nome}, {detto}, usa su e giù per cambiare"), sotto.to_owned(), vec![(AVVIA, "Avvia".to_owned(), true)])
        }
        Some(c) => {
            let resto = rimasto_ms(c, adesso.unix_ms);
            let (detto, sotto, primo) = match c.tempo {
                Tempo::Corre { .. } => {
                    let fine = ora_di_fine(c, adesso);
                    (format!("fino alle {fine}"), format!("fino alle {fine}"), (PAUSA, "Pausa"))
                }
                Tempo::Pausa { rimasto_ms } => {
                    (format!("in pausa, restano {}", rimasto_testo(rimasto_ms)), "In pausa".to_owned(), (RIPRENDI, "Riprendi"))
                }
            };
            let pulsanti = vec![(primo.0, primo.1.to_owned(), true), (PIU_CINQUE, "+5 min".to_owned(), false), (FERMA, "Ferma".to_owned(), false)];
            (tempo_testo(resto), format!("{nome}, {detto}"), sotto, pulsanti)
        }
    };
    let attivo = corsa.is_none();
    let mut interruttori = Vec::with_capacity(3);
    if windows {
        interruttori.push((BLOCCA, "scudo", sito_riassunto(siti), regole.blocca, attivo));
    }
    interruttori.push((SOLO_CLAUDE, "campanello", "Solo Claude ti disturba".to_owned(), regole.solo_claude, attivo));
    if windows {
        interruttori.push((MUSICA, "musica", "La musica resta accesa".to_owned(), regole.musica, attivo));
    }
    let nota = if regole.nascondi { "La pillola si ritira finché dura".to_owned() } else { String::new() };
    // C20, D20: la riga dei conteggi del guardiano, che esiste solo su Windows (C13): altrove il
    // ponte passa sempre `None` e il piede resta vuoto.
    #[cfg(any(windows, test))]
    let piede = conteggi.and_then(|(fermate, indietro, comunque)| super::guardiano::riga_conteggi(fermate, indietro, comunque)).unwrap_or_default();
    #[cfg(not(any(windows, test)))]
    let piede = {
        let _ = conteggi;
        String::new()
    };
    DettaglioFocus { valore, narratore_valore, sotto, ruotabile: attivo, pulsanti, interruttori, nota, piede }
}

/// L'ordine di Tab nel dettaglio (ridisegno §5.9): il tempo (se si cambia), i pulsanti, gli
/// interruttori che si azionano. 0 = il tempo, 10 + i i pulsanti, 20 + i gli interruttori.
pub fn ordine_dettaglio(d: &DettaglioFocus) -> Vec<i32> {
    let tempo = d.ruotabile.then_some(0);
    let pulsanti = (0..d.pulsanti.len() as i32).map(|i| 10 + i);
    let interruttori = d.interruttori.iter().enumerate().filter(|(_, x)| x.4).map(|(i, _)| 20 + i as i32);
    tempo.into_iter().chain(pulsanti).chain(interruttori).collect()
}

/// I minuti o l'ora di fine salvati → una durata, riportata nei limiti (T11). Se mancano tutti e
/// due vale `base`.
fn durata_da_config(minuti: Option<u32>, fino_alle: Option<u32>, base: Durata) -> Durata {
    match (minuti, fino_alle) {
        (Some(n), _) => Durata::Minuti(minuti_nei_limiti(n)),
        (None, Some(m)) => Durata::FinoAlle(m.min(FINE_MAX)),
        (None, None) => base,
    }
}

fn durata_in_config(d: Durata) -> (Option<u32>, Option<u32>) {
    match d {
        Durata::Minuti(n) => (Some(n), None),
        Durata::FinoAlle(m) => (None, Some(m)),
    }
}

/// Le regole salvate per `m`; assente o strano → quelle di serie, i valori fuori misura nei limiti
/// (minuti 5–600, ora di fine 0:00–23:30). `nascondi` non si salva: viene dalla modalità.
pub fn regole_da_config(c: &ConfigFocus, m: Modalita) -> Regole {
    let base = predefinite(m);
    match c.modalita.iter().find(|x| x.id == m.id()) {
        None => base,
        Some(x) => Regole {
            durata: durata_da_config(x.minuti, x.fino_alle, base.durata),
            blocca: x.blocca,
            solo_claude: x.solo_claude,
            musica: x.musica,
            nascondi: base.nascondi,
        },
    }
}

/// La modalità scelta da fermo; vuota o sconosciuta → Lavoro.
pub fn scelta_da_config(c: &ConfigFocus) -> Modalita {
    Modalita::da_id(&c.scelta).unwrap_or(Modalita::Lavoro)
}

/// La corsa salvata, se ha ancora senso (D7, T11): `None` se è finita, se non dice né `fine_ms` né
/// `rimasto_ms` (o li dice entrambi), se dura oltre il tetto di 34 h (con un minuto di tolleranza),
/// se i numeri sono incoerenti (durata fuori da 1 ms–34 h, rimasto più lungo della durata, fine
/// prima dell'inizio) o se l'id è sconosciuto. Nessuna aritmetica può andare in overflow.
pub fn corsa_da_config(c: &ConfigFocus, adesso_ms: i64) -> Option<Corsa> {
    let s = c.corsa.as_ref()?;
    let modalita = Modalita::da_id(&s.id)?;
    if s.durata_ms <= 0 || s.durata_ms > TETTO_MS {
        return None;
    }
    let tempo = match (s.fine_ms, s.rimasto_ms) {
        (Some(fine_ms), None) => {
            let rimasto = fine_ms.checked_sub(adesso_ms)?;
            // Finita, oltre il tetto (orologio spostato, file manomesso) o con l'inizio nel futuro.
            if rimasto <= 0 || rimasto > TETTO_MS + MIN_MS || rimasto > s.durata_ms.saturating_add(MIN_MS) {
                return None;
            }
            Tempo::Corre { fine_ms }
        }
        (None, Some(rimasto_ms)) => {
            if rimasto_ms <= 0 || rimasto_ms > TETTO_MS || rimasto_ms > s.durata_ms {
                return None;
            }
            Tempo::Pausa { rimasto_ms }
        }
        _ => return None,
    };
    let base = predefinite(modalita);
    let regole = Regole {
        durata: durata_da_config(s.minuti, s.fino_alle, base.durata),
        blocca: s.blocca,
        solo_claude: s.solo_claude,
        musica: s.musica,
        nascondi: base.nascondi,
    };
    Some(Corsa { modalita, regole, tempo, durata_ms: s.durata_ms })
}

/// Scrive **solo** `scelta`, `modalita` e `corsa`: ciò che G3 aggiunge a `ConfigFocus`
/// (`guardiano`, `oggi`) resta com'è (C7). Si salvano solo le modalità diverse dalle predefinite;
/// `regole` è nell'ordine di `Modalita::TUTTE`.
///
/// Spec §1.7 (H1, Task 1): ciò che una versione più nuova ha scritto resta. Ogni modalità tiene le
/// chiavi sconosciute della sua voce salvata (una tornata di serie con chiavi sconosciute si scrive
/// lo stesso, con le regole di serie), le modalità con un id sconosciuto restano tali e quali al
/// loro posto, e la corsa tiene le sue se è la stessa modalità di quella salvata. La corsa di una
/// modalità sconosciuta resta finché non ne parte una di qui.
///
/// Anche `scelta` si scrive solo se è un'altra da quella che si legge: una vuota vale già Lavoro, e una sconosciuta
/// resta. Il Focus passa di qui a ogni avvio, e scrivere `lavoro` al posto di niente farebbe nascere
/// `assistente.json` senza un gesto (dopo un import dalla v2 non riuscito, non si ritenterebbe più).
pub fn in_config(scelta: Modalita, regole: &[Regole; 4], corsa: Option<&Corsa>, c: &mut ConfigFocus) {
    if scelta_da_config(c) != scelta {
        c.scelta = scelta.id().to_owned();
    }
    let vecchie = std::mem::take(&mut c.modalita);
    let extra_di = |id: &str| vecchie.iter().find(|x| x.id == id).map(|x| x.extra.clone()).unwrap_or_default();
    c.modalita = Modalita::TUTTE
        .iter()
        .zip(regole)
        .filter_map(|(m, r)| {
            let extra = extra_di(m.id());
            if *r == predefinite(*m) && extra.is_empty() {
                return None;
            }
            let (minuti, fino_alle) = durata_in_config(r.durata);
            Some(ConfigModalita { id: m.id().to_owned(), minuti, fino_alle, blocca: r.blocca, solo_claude: r.solo_claude, musica: r.musica, extra })
        })
        .collect();
    let sconosciuta = |x: &ConfigModalita| !x.id.is_empty() && Modalita::da_id(&x.id).is_none();
    conserva_sconosciute(&mut c.modalita, &vecchie, |x| x.id.as_str(), sconosciuta);
    let extra_corsa = match (corsa, &c.corsa) {
        (Some(k), Some(s)) if s.id == k.modalita.id() => s.extra.clone(),
        _ => Default::default(),
    };
    // Senza una corsa di qui, quella di una modalità sconosciuta (che qui non si vede né corre)
    // resta per la versione che la conosce; una corsa nota finita si toglie.
    let sconosciuta_salvata = c.corsa.take().filter(|s| !s.id.is_empty() && Modalita::da_id(&s.id).is_none());
    c.corsa = corsa.map(|k| {
        let (minuti, fino_alle) = durata_in_config(k.regole.durata);
        let (fine_ms, rimasto_ms) = match k.tempo {
            Tempo::Corre { fine_ms } => (Some(fine_ms), None),
            Tempo::Pausa { rimasto_ms } => (None, Some(rimasto_ms)),
        };
        ConfigCorsa {
            id: k.modalita.id().to_owned(),
            fine_ms,
            rimasto_ms,
            durata_ms: k.durata_ms,
            blocca: k.regole.blocca,
            solo_claude: k.regole.solo_claude,
            musica: k.regole.musica,
            minuti,
            fino_alle,
            extra: extra_corsa,
        }
    })
    .or(sconosciuta_salvata);
}

#[cfg(test)]
mod test {
    use super::*;
    use casa_core::config::Extra;
    use crate::moduli::{controlla, Tono};
    use chrono::{NaiveDate, NaiveDateTime, TimeDelta};
    use std::time::{Duration, Instant};

    const MIN: i64 = 60_000;
    const ORA: i64 = 60 * MIN;

    fn alle(mese: u32, giorno: u32, h: u32, m: u32) -> NaiveDateTime {
        NaiveDate::from_ymd_opt(2026, mese, giorno).unwrap().and_hms_opt(h, m, 0).unwrap()
    }

    /// Un'ora (più o meno) qualunque, sempre la stessa.
    fn scarto_fisso(_: NaiveDateTime) -> i32 {
        60
    }

    /// La notte del passaggio all'ora legale (29/3/2026): +60 prima delle 2:00 locali, +120 dopo.
    fn verso_l_ora_legale(l: NaiveDateTime) -> i32 {
        if l < alle(3, 29, 2, 0) { 60 } else { 120 }
    }

    /// La notte del ritorno all'ora solare (25/10/2026): +120 prima delle 3:00 locali, +60 dopo.
    fn verso_l_ora_solare(l: NaiveDateTime) -> i32 {
        if l < alle(10, 25, 3, 0) { 120 } else { 60 }
    }

    /// Un orologio coerente: i ms veri si ricavano dall'ora locale col suo scarto.
    fn adesso(locale: NaiveDateTime, scarto: fn(NaiveDateTime) -> i32) -> Adesso {
        Adesso { unix_ms: locale.and_utc().timestamp_millis() - scarto(locale) as i64 * MIN, locale, scarto }
    }

    fn dopo(a: Adesso, ms: i64) -> Adesso {
        Adesso { unix_ms: a.unix_ms + ms, locale: a.locale + TimeDelta::milliseconds(ms), scarto: a.scarto }
    }

    fn t0() -> Adesso {
        adesso(alle(12, 15, 14, 52), scarto_fisso)
    }

    #[test]
    fn predefinite_come_la_spec() {
        let l = predefinite(Modalita::Lavoro);
        assert_eq!(l, Regole { durata: Durata::Minuti(50), blocca: true, solo_claude: true, musica: true, nascondi: false });
        let s = predefinite(Modalita::Studio);
        assert_eq!(s, Regole { durata: Durata::Minuti(25), ..l });
        let n = predefinite(Modalita::Sonno);
        assert_eq!(n, Regole { durata: Durata::FinoAlle(420), blocca: false, solo_claude: true, musica: false, nascondi: false });
        let g = predefinite(Modalita::Gioco);
        assert_eq!(g, Regole { durata: Durata::Minuti(120), blocca: false, solo_claude: true, musica: true, nascondi: true });
        // Identità delle modalità: id, nome, icona e ritorno dall'id.
        let ids: Vec<_> = Modalita::TUTTE.iter().map(|m| m.id()).collect();
        assert_eq!(ids, ["lavoro", "studio", "sonno", "gioco"]);
        let nomi: Vec<_> = Modalita::TUTTE.iter().map(|m| m.nome()).collect();
        assert_eq!(nomi, ["Lavoro", "Studio", "Sonno", "Gioco"]);
        for m in Modalita::TUTTE {
            assert_eq!(Modalita::da_id(m.id()), Some(m));
        }
        assert_eq!(Modalita::da_id("Lavoro"), None);
        assert_eq!(Modalita::da_id(""), None);
    }

    #[test]
    fn corsa_conta_alla_rovescia() {
        let t = t0();
        let c = avvia(Modalita::Lavoro, predefinite(Modalita::Lavoro), t);
        assert_eq!(c.modalita, Modalita::Lavoro);
        assert_eq!(c.tempo, Tempo::Corre { fine_ms: t.unix_ms + 50 * MIN });
        assert_eq!(c.durata_ms, 50 * MIN);
        assert_eq!(rimasto_ms(&c, t.unix_ms + 10 * MIN), 40 * MIN);
        assert!(!finita(&c, t.unix_ms + 50 * MIN - 1000), "a 49:59 non è finita");
        assert!(finita(&c, t.unix_ms + 50 * MIN));
        assert_eq!(rimasto_ms(&c, t.unix_ms + 80 * MIN), 0, "dopo la fine mai negativo");
        // Una regola fuori dai limiti (configurazione manomessa) non fa una corsa fuori dai limiti.
        let troppo = Regole { durata: Durata::Minuti(100_000), ..predefinite(Modalita::Lavoro) };
        assert_eq!(avvia(Modalita::Lavoro, troppo, t).durata_ms, MINUTI_MAX as i64 * MIN);
        let poco = Regole { durata: Durata::Minuti(0), ..predefinite(Modalita::Lavoro) };
        assert_eq!(avvia(Modalita::Lavoro, poco, t).durata_ms, MINUTI_MIN as i64 * MIN);
    }

    #[test]
    fn pausa_ferma_il_tempo() {
        let t = t0().unix_ms;
        let c = avvia(Modalita::Lavoro, predefinite(Modalita::Lavoro), t0());
        let p = pausa(c, t + 10 * MIN);
        assert_eq!(p.tempo, Tempo::Pausa { rimasto_ms: 40 * MIN });
        assert_eq!(rimasto_ms(&p, t + 25 * MIN), 40 * MIN, "in pausa il tempo non scorre");
        assert!(!finita(&p, t + 500 * MIN));
        assert_eq!(pausa(p, t + 20 * MIN), p, "una seconda pausa non cambia nulla");
        let r = riprendi(p, t + 30 * MIN);
        assert_eq!(r.tempo, Tempo::Corre { fine_ms: t + 70 * MIN });
        assert_eq!(riprendi(r, t + 40 * MIN), r, "riprendere chi corre non cambia nulla");
        assert_eq!(r.durata_ms, 50 * MIN, "la pausa non allunga la durata della corsa");
        // +5 min in pausa aggiunge al rimasto, e alla durata della corsa.
        let piu = piu_cinque(p, t + 20 * MIN);
        assert_eq!(piu.tempo, Tempo::Pausa { rimasto_ms: 45 * MIN });
        assert_eq!(piu.durata_ms, 55 * MIN);
        // +5 min in corsa sposta la fine.
        let piu = piu_cinque(c, t + 10 * MIN);
        assert_eq!(piu.tempo, Tempo::Corre { fine_ms: t + 55 * MIN });
        assert_eq!(piu.durata_ms, 55 * MIN);
    }

    #[test]
    fn piu_cinque_mai_oltre_il_tetto() {
        let t = t0();
        let mut c = avvia(Modalita::Lavoro, predefinite(Modalita::Lavoro), t);
        for _ in 0..1000 {
            c = piu_cinque(c, t.unix_ms);
        }
        assert_eq!(rimasto_ms(&c, t.unix_ms), TETTO_MS);
        // Un rimasto assurdo (i64::MAX) non va in overflow.
        let enorme = Corsa { tempo: Tempo::Pausa { rimasto_ms: i64::MAX }, ..c };
        let _ = piu_cinque(enorme, t.unix_ms);
        assert_eq!(c.durata_ms, TETTO_MS, "la durata cresce solo di quanto si è aggiunto davvero");
        let mut p = pausa(avvia(Modalita::Studio, predefinite(Modalita::Studio), t), t.unix_ms);
        for _ in 0..1000 {
            p = piu_cinque(p, t.unix_ms);
        }
        assert_eq!(p.tempo, Tempo::Pausa { rimasto_ms: TETTO_MS });
    }

    #[test]
    fn sonno_oltre_la_mezzanotte() {
        let sonno = predefinite(Modalita::Sonno);
        let a = adesso(alle(12, 15, 23, 0), scarto_fisso);
        let c = avvia(Modalita::Sonno, sonno, a);
        assert_eq!(c.durata_ms, 8 * ORA);
        assert_eq!(c.tempo, Tempo::Corre { fine_ms: a.unix_ms + 8 * ORA });
        assert_eq!(ora_di_fine(&c, a), "7:00");
        let a = adesso(alle(12, 16, 6, 59), scarto_fisso);
        assert_eq!(avvia(Modalita::Sonno, sonno, a).durata_ms, MIN, "alle 6:59 un minuto");
        let a = adesso(alle(12, 16, 7, 0), scarto_fisso);
        assert_eq!(avvia(Modalita::Sonno, sonno, a).durata_ms, 24 * ORA, "alle 7:00 il giorno dopo");
        // La notte del passaggio all'ora legale: 7:00 locali sono 7 h dopo le 23:00, non 8.
        let a = adesso(alle(3, 28, 23, 0), verso_l_ora_legale);
        let c = avvia(Modalita::Sonno, sonno, a);
        assert_eq!(c.tempo, Tempo::Corre { fine_ms: alle(3, 29, 7, 0).and_utc().timestamp_millis() - 120 * MIN });
        assert_eq!(c.durata_ms, 7 * ORA);
        assert_eq!(ora_di_fine(&c, a), "7:00", "il testo dice comunque le 7:00");
        assert_eq!(ora_di_fine(&c, dopo(a, 3 * ORA)), "7:00", "anche dopo il salto");
        // Il ritorno all'ora solare: 9 h.
        let a = adesso(alle(10, 24, 23, 0), verso_l_ora_solare);
        let c = avvia(Modalita::Sonno, sonno, a);
        assert_eq!(c.durata_ms, 9 * ORA);
        assert_eq!(ora_di_fine(&c, a), "7:00");
    }

    #[test]
    fn rotella_nei_limiti() {
        let lavoro = predefinite(Modalita::Lavoro);
        assert_eq!(ruota(lavoro, 3).durata, Durata::Minuti(65));
        let con = |d| Regole { durata: d, ..lavoro };
        assert_eq!(ruota(con(Durata::Minuti(5)), -1).durata, Durata::Minuti(5));
        assert_eq!(ruota(con(Durata::Minuti(600)), 1).durata, Durata::Minuti(600));
        assert_eq!(ruota(con(Durata::Minuti(50)), i32::MAX).durata, Durata::Minuti(MINUTI_MAX));
        assert_eq!(ruota(con(Durata::Minuti(50)), i32::MIN).durata, Durata::Minuti(MINUTI_MIN));
        assert_eq!(ruota(predefinite(Modalita::Sonno), 1).durata, Durata::FinoAlle(450));
        assert_eq!(ruota(con(Durata::FinoAlle(1410)), 1).durata, Durata::FinoAlle(1410));
        assert_eq!(ruota(con(Durata::FinoAlle(0)), -1).durata, Durata::FinoAlle(0));
        assert_eq!(ruota(con(Durata::FinoAlle(420)), i32::MIN).durata, Durata::FinoAlle(0));
        assert_eq!(ruota(con(Durata::FinoAlle(420)), i32::MAX).durata, Durata::FinoAlle(1410));
        // Il resto delle regole non cambia.
        assert_eq!(Regole { durata: lavoro.durata, ..ruota(lavoro, 2) }, lavoro);
    }

    #[test]
    fn tempo_testo_breve() {
        assert_eq!(tempo_testo(2_530_000), "42:10");
        assert_eq!(tempo_testo(3_900_000), "1:05:00");
        assert_eq!(tempo_testo(59_000), "0:59");
        assert_eq!(tempo_testo(-5_000), "0:00");
        for ms in [2_530_000, 3_900_000, 59_000, 0] {
            assert_eq!(tempo_testo(ms), crate::claude::durata_breve(Duration::from_millis(ms as u64)));
        }
    }

    #[test]
    fn effetti_per_modalita_e_sistema() {
        let e = effetti(&predefinite(Modalita::Lavoro), true);
        assert_eq!(e, Effetti { solo_claude: true, pausa_musica: false, ritirata: false, guardiano: true });
        assert!(effetti(&predefinite(Modalita::Sonno), true).pausa_musica);
        assert!(!effetti(&predefinite(Modalita::Sonno), true).guardiano);
        assert!(effetti(&predefinite(Modalita::Gioco), true).ritirata);
        assert!(!effetti(&predefinite(Modalita::Lavoro), true).ritirata);
        // Fuori da Windows: niente guardiano né pausa della musica, il resto sì.
        let fuori = effetti(&predefinite(Modalita::Lavoro), false);
        assert_eq!(fuori, Effetti { solo_claude: true, ..Effetti::default() });
        let sonno = effetti(&predefinite(Modalita::Sonno), false);
        assert_eq!(sonno, Effetti { solo_claude: true, ..Effetti::default() });
        assert!(effetti(&predefinite(Modalita::Gioco), false).ritirata);
    }

    #[test]
    fn testi_della_carta() {
        let t = t0();
        let lavoro = predefinite(Modalita::Lavoro);
        // Fermo.
        let r = riassunto(Modalita::Lavoro, &lavoro, None, t);
        assert_eq!((r.tono, r.titolo.as_str(), r.sec.as_str()), (Tono::Calmo, "Pronto", "Lavoro · 50 min"));
        let a = r.azione.as_ref().expect("azione");
        assert_eq!((a.id, a.testo.as_str(), a.icona, a.delicata), (AVVIA, "Avvia", "play", false));
        assert_eq!(r.r1.fatto, "Focus pronto");
        assert_eq!(r.misura, None);
        assert_eq!(controlla("focus", &r), Ok(()));
        let r = riassunto(Modalita::Sonno, &predefinite(Modalita::Sonno), None, t);
        assert_eq!((r.titolo.as_str(), r.sec.as_str()), ("Pronto", "Sonno · alle 7:00"));
        assert_eq!(controlla("focus", &r), Ok(()));
        // In corsa: avviato alle 14:52, fino alle 15:42.
        let c = avvia(Modalita::Lavoro, lavoro, t);
        let r = riassunto(Modalita::Lavoro, &lavoro, Some(&c), dopo(t, 8 * MIN));
        assert_eq!((r.tono, r.titolo.as_str(), r.sec.as_str()), (Tono::Attivo, "Lavoro", "fino alle 15:42"));
        let a = r.azione.as_ref().expect("azione");
        assert_eq!((a.id, a.testo.as_str(), a.icona), (FERMA, "Ferma", "square"));
        assert_eq!(r.r1.fatto, "Lavoro fino alle 15:42");
        assert_eq!(controlla("focus", &r), Ok(()));
        // La corsa vince sulla modalità scelta nell'elenco.
        assert_eq!(riassunto(Modalita::Gioco, &predefinite(Modalita::Gioco), Some(&c), t).titolo, "Lavoro");
        // In pausa a 8 min: ne restano 42.
        let p = pausa(c, t.unix_ms + 8 * MIN);
        let r = riassunto(Modalita::Lavoro, &lavoro, Some(&p), dopo(t, 20 * MIN));
        assert_eq!((r.tono, r.titolo.as_str(), r.sec.as_str()), (Tono::Calmo, "Lavoro", "In pausa · 42 min"));
        assert_eq!(r.azione.as_ref().map(|a| a.id), Some(FERMA));
        assert_eq!(r.r1.fatto, "Lavoro in pausa");
        assert_eq!(controlla("focus", &r), Ok(()));
        // I minuti della pausa si arrotondano per eccesso: mai «0 min» con del tempo che resta.
        let p = pausa(c, t.unix_ms + 50 * MIN - 1000);
        assert_eq!(riassunto(Modalita::Lavoro, &lavoro, Some(&p), t).sec, "In pausa · 1 min");
        let p = pausa(c, t.unix_ms + 8 * MIN - 1000);
        assert_eq!(riassunto(Modalita::Lavoro, &lavoro, Some(&p), t).sec, "In pausa · 43 min");
        // Da 1000 minuti in su (molti «+5 min») le ore, per eccesso.
        let in_pausa = |rimasto_ms| Corsa { tempo: Tempo::Pausa { rimasto_ms }, ..c };
        assert_eq!(riassunto(Modalita::Lavoro, &lavoro, Some(&in_pausa(999 * MIN)), t).sec, "In pausa · 999 min");
        assert_eq!(riassunto(Modalita::Lavoro, &lavoro, Some(&in_pausa(1000 * MIN)), t).sec, "In pausa · 17 h");
        assert_eq!(riassunto(Modalita::Lavoro, &lavoro, Some(&in_pausa(TETTO_MS)), t).sec, "In pausa · 34 h");
        let piu_largo = riassunto(Modalita::Lavoro, &lavoro, Some(&in_pausa(998 * MIN)), t);
        assert_eq!((piu_largo.sec.as_str(), controlla("focus", &piu_largo)), ("In pausa · 998 min", Ok(())));
    }

    #[test]
    fn testi_della_carta_ai_limiti() {
        for m in Modalita::TUTTE {
            for durata in [Durata::Minuti(MINUTI_MAX), Durata::Minuti(MINUTI_MIN), Durata::FinoAlle(1410), Durata::FinoAlle(0)] {
                let r = Regole { durata, ..predefinite(m) };
                for (h, mi) in [(0, 0), (13, 28), (23, 59), (22, 58)] {
                    let a = adesso(alle(12, 15, h, mi), scarto_fisso);
                    let c = avvia(m, r, a);
                    let piena = {
                        let mut p = pausa(c, a.unix_ms);
                        for _ in 0..1000 {
                            p = piu_cinque(p, a.unix_ms);
                        }
                        p
                    };
                    for (stato, x) in [
                        ("fermo", riassunto(m, &r, None, a)),
                        ("in corsa", riassunto(m, &r, Some(&c), a)),
                        ("in pausa", riassunto(m, &r, Some(&pausa(c, a.unix_ms)), a)),
                        ("in pausa al tetto", riassunto(m, &r, Some(&piena), a)),
                    ] {
                        assert_eq!(controlla("focus", &x), Ok(()), "{m:?} {durata:?} {stato}: {x:?}");
                        assert_eq!(x.titolo_intero, None, "il titolo non si accorcia: Narrator lo legge così");
                        for testo in [&x.titolo, &x.sec, &x.sec_intera, &x.r1.fatto] {
                            assert!(!testo.contains('…'), "{m:?} {durata:?} {stato}: «{testo}»");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn attivita_con_rovescia() {
        use crate::arbitro::Rovescia;
        let t = t0();
        let ora = Instant::now();
        let c = avvia(Modalita::Lavoro, predefinite(Modalita::Lavoro), t);
        let a = attivita(Some(&c), dopo(t, 10 * MIN), ora).expect("in corsa c'è");
        assert_eq!(a.rovescia, Some(Rovescia::Fino(ora + Duration::from_secs(40 * 60))));
        assert_eq!((a.modulo, a.id.as_str(), a.nome.as_str(), a.resto.as_str()), ("focus", "focus", "Lavoro", ""));
        assert_eq!((a.dal, a.copertina), (None, false));
        let p = pausa(c, t.unix_ms + 8 * MIN);
        let a = attivita(Some(&p), dopo(t, 30 * MIN), ora).expect("in pausa c'è");
        assert_eq!(a.rovescia, Some(Rovescia::Fermo(Duration::from_secs(42 * 60))));
        assert_eq!((a.nome.as_str(), a.resto.as_str()), ("Lavoro", "in pausa"));
        assert_eq!(attivita(None, t, ora), None);
        // Finita: non è più un'attività (al suo posto arriva il fatto).
        assert_eq!(attivita(Some(&c), dopo(t, 50 * MIN), ora), None);
    }

    #[test]
    fn fatto_alla_fine() {
        let t = Instant::now();
        let c = avvia(Modalita::Lavoro, predefinite(Modalita::Lavoro), t0());
        let f = fatto(&c, t);
        assert_eq!((f.modulo, f.nome.as_str(), f.resto.as_str()), ("focus", "Focus finito", "Lavoro"));
        assert_eq!((f.durata, f.finito, f.visto_alle), (Some(Duration::from_secs(50 * 60)), t, None));
    }

    #[test]
    fn riassunto_dei_siti() {
        assert_eq!(sito_riassunto(&["YouTube", "TikTok", "Instagram"]), "Blocca YouTube, TikTok +1");
        assert_eq!(sito_riassunto(&[]), "Blocca le distrazioni");
        assert_eq!(sito_riassunto(&["YouTube"]), "Blocca YouTube");
        assert_eq!(sito_riassunto(&["YouTube", "TikTok"]), "Blocca YouTube, TikTok");
        let tutti: Vec<&str> = SITI.iter().map(|s| s.nome).collect();
        assert_eq!(sito_riassunto(&tutti), "Blocca YouTube, TikTok +7");
    }

    #[test]
    fn siti_della_spec() {
        let ids: Vec<&str> = SITI.iter().map(|s| s.id).collect();
        assert_eq!(ids, ["youtube", "tiktok", "instagram", "x", "reddit", "facebook", "netflix", "twitch", "discord"]);
        let nomi: Vec<&str> = SITI.iter().map(|s| s.nome).collect();
        assert_eq!(nomi, ["YouTube", "TikTok", "Instagram", "X", "Reddit", "Facebook", "Netflix", "Twitch", "Discord"]);
        let mut unici = ids.clone();
        unici.sort_unstable();
        unici.dedup();
        assert_eq!(unici.len(), SITI.len(), "nessun doppione");
    }

    /// Le icone delle azioni della carta e degli interruttori della pagina esistono in
    /// `pannello::icona` (un nome sconosciuto darebbe un'immagine vuota in silenzio).
    #[test]
    fn icone_esistono() {
        crate::test_ui::piattaforma_di_prova();
        let t = t0();
        let c = avvia(Modalita::Lavoro, predefinite(Modalita::Lavoro), t);
        let azioni = [riassunto(Modalita::Lavoro, &predefinite(Modalita::Lavoro), None, t), riassunto(Modalita::Lavoro, &c.regole, Some(&c), t)];
        let d = dettaglio(Modalita::Lavoro, &predefinite(Modalita::Lavoro), None, t, true, &nomi_dei_siti(), None);
        let nomi = azioni
            .iter()
            .filter_map(|r| r.azione.as_ref().map(|a| a.icona))
            .chain(d.interruttori.iter().map(|i| i.1))
            .chain(["focus"]);
        for nome in nomi {
            assert!(crate::pannello::icona(nome).size().width > 0, "icona «{nome}»");
        }
    }

    fn nomi_dei_siti() -> Vec<&'static str> {
        SITI.iter().map(|s| s.nome).collect()
    }

    /// (id, testo, primario) dei pulsanti del dettaglio, coi testi come `&str`.
    fn pulsanti(d: &DettaglioFocus) -> Vec<(&str, &str, bool)> {
        d.pulsanti.iter().map(|(id, testo, primario)| (*id, testo.as_str(), *primario)).collect()
    }

    /// (id, acceso, attivo) degli interruttori del dettaglio.
    fn interruttori(d: &DettaglioFocus) -> Vec<(&str, bool, bool)> {
        d.interruttori.iter().map(|(id, _, _, acceso, attivo)| (*id, *acceso, *attivo)).collect()
    }

    /// G2.5: Lavoro pronto su Windows: il tempo «50:00» che si cambia (spinbox), «Avvia» primario e
    /// tre interruttori attivi coi testi di D9; fuori da Windows solo «Solo Claude».
    #[test]
    fn dettaglio_da_fermo() {
        let t = t0();
        let lavoro = predefinite(Modalita::Lavoro);
        let d = dettaglio(Modalita::Lavoro, &lavoro, None, t, true, &nomi_dei_siti(), None);
        assert_eq!((d.valore.as_str(), d.ruotabile), ("50:00", true));
        assert_eq!(d.narratore_valore, "Lavoro, 50 minuti, usa su e giù per cambiare");
        assert_eq!(pulsanti(&d), [(AVVIA, "Avvia", true)]);
        assert_eq!(interruttori(&d), [("blocca", true, true), ("solo_claude", true, true), ("musica", true, true)]);
        let testi: Vec<&str> = d.interruttori.iter().map(|i| i.2.as_str()).collect();
        assert_eq!(testi, ["Blocca YouTube, TikTok +7", "Solo Claude ti disturba", "La musica resta accesa"]);
        let icone: Vec<&str> = d.interruttori.iter().map(|i| i.1).collect();
        assert_eq!(icone, ["scudo", "campanello", "musica"]);
        assert_eq!((d.nota.as_str(), d.piede.as_str()), ("", ""));
        // Le regole cambiate della modalità scelta: il tempo e gli interruttori le seguono.
        let cambiate = Regole { durata: Durata::Minuti(65), blocca: false, ..lavoro };
        let d = dettaglio(Modalita::Lavoro, &cambiate, None, t, true, &nomi_dei_siti(), None);
        assert_eq!(d.valore, "1:05:00");
        assert_eq!(interruttori(&d)[0], ("blocca", false, true));
        // Con la lista dei siti vuota (G3: tutti spenti).
        let d = dettaglio(Modalita::Lavoro, &lavoro, None, t, true, &[], None);
        assert_eq!(d.interruttori[0].2, "Blocca le distrazioni");
        // Fuori da Windows: né «Blocca…» né la musica (D11).
        let d = dettaglio(Modalita::Lavoro, &lavoro, None, t, false, &nomi_dei_siti(), None);
        assert_eq!(interruttori(&d), [("solo_claude", true, true)]);
    }

    /// G2.5: in corsa il valore è quanto resta e la riga sotto l'ora di fine; il tempo non si
    /// cambia, gli interruttori si vedono ma non si azionano; «Pausa» (primario), «+5 min», «Ferma».
    /// In pausa «Riprendi».
    #[test]
    fn dettaglio_in_corsa() {
        let t = t0();
        let lavoro = predefinite(Modalita::Lavoro);
        let c = avvia(Modalita::Lavoro, lavoro, t);
        let a = dopo(t, 8 * MIN - 10_000);
        let d = dettaglio(Modalita::Lavoro, &lavoro, Some(&c), a, true, &nomi_dei_siti(), None);
        assert_eq!((d.valore.as_str(), d.sotto.as_str(), d.ruotabile), ("42:10", "fino alle 15:42", false));
        assert_eq!(pulsanti(&d), [(PAUSA, "Pausa", true), (PIU_CINQUE, "+5 min", false), (FERMA, "Ferma", false)]);
        assert_eq!(interruttori(&d), [("blocca", true, false), ("solo_claude", true, false), ("musica", true, false)]);
        // Narrator: niente secondi che corrono, il nome resta lo stesso da un secondo all'altro.
        assert_eq!(d.narratore_valore, "Lavoro, fino alle 15:42");
        let un_secondo_dopo = dettaglio(Modalita::Lavoro, &lavoro, Some(&c), dopo(a, 1000), true, &nomi_dei_siti(), None);
        assert_eq!(un_secondo_dopo.narratore_valore, d.narratore_valore);
        assert_eq!(un_secondo_dopo.valore, "42:09");
        // La corsa vince sulla modalità scelta nell'elenco (anche per le regole).
        let d = dettaglio(Modalita::Gioco, &predefinite(Modalita::Gioco), Some(&c), a, true, &nomi_dei_siti(), None);
        assert_eq!((d.valore.as_str(), d.nota.as_str()), ("42:10", ""));
        // In pausa: «Riprendi», il tempo fermo.
        let p = pausa(c, t.unix_ms + 8 * MIN);
        let d = dettaglio(Modalita::Lavoro, &lavoro, Some(&p), dopo(t, 30 * MIN), true, &nomi_dei_siti(), None);
        assert_eq!((d.valore.as_str(), d.sotto.as_str(), d.ruotabile), ("42:00", "In pausa", false));
        assert_eq!(pulsanti(&d), [(RIPRENDI, "Riprendi", true), (PIU_CINQUE, "+5 min", false), (FERMA, "Ferma", false)]);
        assert_eq!(d.narratore_valore, "Lavoro, in pausa, restano 42 min");
    }

    /// G2.5: il Gioco ha la nota della ritirata; il Sonno dice l'ora di fine, anche a Narrator.
    #[test]
    fn dettaglio_di_gioco_e_sonno() {
        let t = t0();
        let d = dettaglio(Modalita::Gioco, &predefinite(Modalita::Gioco), None, t, true, &nomi_dei_siti(), None);
        assert_eq!((d.valore.as_str(), d.nota.as_str()), ("2:00:00", "La pillola si ritira finché dura"));
        let g = avvia(Modalita::Gioco, predefinite(Modalita::Gioco), t);
        let d = dettaglio(Modalita::Lavoro, &predefinite(Modalita::Lavoro), Some(&g), t, true, &nomi_dei_siti(), None);
        assert_eq!(d.nota, "La pillola si ritira finché dura", "anche in corsa");
        let d = dettaglio(Modalita::Sonno, &predefinite(Modalita::Sonno), None, t, true, &nomi_dei_siti(), None);
        assert_eq!((d.valore.as_str(), d.sotto.as_str(), d.ruotabile), ("7:00", "ora di fine", true));
        assert_eq!(d.narratore_valore, "Sonno, fino alle 7:00, usa su e giù per cambiare");
        assert_eq!(interruttori(&d), [("blocca", false, true), ("solo_claude", true, true), ("musica", false, true)]);
        assert_eq!(d.nota, "");
        let d = dettaglio(Modalita::Sonno, &Regole { durata: Durata::FinoAlle(1410), ..predefinite(Modalita::Sonno) }, None, t, true, &[], None);
        assert_eq!(d.valore, "23:30");
    }

    /// G2.5, ridisegno §5.9: l'ordine di Tab nel dettaglio viene da qui. Fermo: il tempo, «Avvia»,
    /// i tre interruttori; in corsa solo i tre pulsanti (il tempo e gli interruttori non si
    /// azionano).
    #[test]
    fn ordine_di_tab_del_dettaglio() {
        let t = t0();
        let lavoro = predefinite(Modalita::Lavoro);
        let fermo = dettaglio(Modalita::Lavoro, &lavoro, None, t, true, &nomi_dei_siti(), None);
        assert_eq!(ordine_dettaglio(&fermo), [0, 10, 20, 21, 22]);
        let c = avvia(Modalita::Lavoro, lavoro, t);
        let corsa = dettaglio(Modalita::Lavoro, &lavoro, Some(&c), t, true, &nomi_dei_siti(), None);
        assert_eq!(ordine_dettaglio(&corsa), [10, 11, 12]);
        let fuori = dettaglio(Modalita::Lavoro, &lavoro, None, t, false, &nomi_dei_siti(), None);
        assert_eq!(ordine_dettaglio(&fuori), [0, 10, 20]);
    }

    /// C20: senza conteggi (G2 passa sempre `None`) il piede è vuoto e la nota del Gioco resta.
    #[test]
    fn piede_vuoto_senza_conteggi() {
        let t = t0();
        for m in Modalita::TUTTE {
            let d = dettaglio(m, &predefinite(m), None, t, true, &nomi_dei_siti(), None);
            assert_eq!(d.piede, "", "{m:?}");
        }
        let d = dettaglio(Modalita::Gioco, &predefinite(Modalita::Gioco), None, t, true, &nomi_dei_siti(), None);
        assert_eq!(d.nota, "La pillola si ritira finché dura");
    }

    /// C20, D20 (G3.3): coi conteggi del giorno il piede è la riga dei conteggi, e la nota non
    /// cambia; senza fermate nessuna riga.
    #[test]
    fn piede_coi_conteggi() {
        let t = t0();
        let gioco = predefinite(Modalita::Gioco);
        let d = dettaglio(Modalita::Gioco, &gioco, None, t, true, &nomi_dei_siti(), Some((2, 1, 0)));
        assert_eq!(d.piede, "Oggi: 2 fermate · 1 volta indietro");
        assert_eq!(d.nota, "La pillola si ritira finché dura");
        let d = dettaglio(Modalita::Lavoro, &predefinite(Modalita::Lavoro), None, t, true, &nomi_dei_siti(), Some((3, 2, 1)));
        assert_eq!(d.piede, "Oggi: 3 fermate · 2 volte indietro · 1 aperta comunque");
        assert_eq!(d.nota, "");
        let d = dettaglio(Modalita::Lavoro, &predefinite(Modalita::Lavoro), None, t, true, &nomi_dei_siti(), Some((0, 0, 0)));
        assert_eq!(d.piede, "", "nessuna fermata: nessuna riga");
    }

    /// G3.3: i siti accesi in «Blocca…» dalla configurazione, nell'ordine della lista.
    #[test]
    fn siti_accesi_dalla_configurazione() {
        let nomi = |s: Option<&[String]>| siti_accesi(s).map(|s| s.nome).collect::<Vec<_>>();
        assert_eq!(nomi(None), nomi_dei_siti());
        assert_eq!(nomi(Some(&["Discord".into(), "boh".into(), "youtube".into()])), ["YouTube", "Discord"]);
        assert!(nomi(Some(&[])).is_empty(), "lista vuota = nessun sito");
    }

    /// G2.5: quattro righe, una per modalità (id = `Modalita::id`), calme; in corsa la modalità che corre è al lavoro («In corso»), in pausa calma
    /// («In pausa»). Narrator: il nome e lo stato, mai i secondi.
    #[test]
    fn righe_della_pagina() {
        use crate::TonoModuloUi as T;
        let riga = |r: &crate::RigaModuloUi| (r.id.to_string(), r.nome.to_string(), r.tono, r.cosa.to_string(), r.narratore.to_string());
        let ferme: Vec<_> = righe_pagina(None).iter().map(riga).collect();
        assert_eq!(
            ferme,
            [
                ("lavoro".into(), "Lavoro".into(), T::Calmo, String::new(), "Lavoro".into()),
                ("studio".into(), "Studio".into(), T::Calmo, String::new(), "Studio".into()),
                ("sonno".into(), "Sonno".into(), T::Calmo, String::new(), "Sonno".into()),
                ("gioco".into(), "Gioco".into(), T::Calmo, String::new(), "Gioco".into()),
            ]
        );
        let c = avvia(Modalita::Studio, predefinite(Modalita::Studio), t0());
        let r = righe_pagina(Some(&c));
        assert_eq!(riga(&r[1]), ("studio".into(), "Studio".into(), T::Attivo, "In corso".into(), "Studio, in corso".into()));
        assert_eq!(r[0].tono, T::Calmo, "in corsa conta la modalità che corre");
        let p = pausa(c, t0().unix_ms);
        let r = righe_pagina(Some(&p));
        assert_eq!(riga(&r[1]), ("studio".into(), "Studio".into(), T::Calmo, "In pausa".into(), "Studio, in pausa".into()));
        assert!(r.iter().all(|x| x.valore.is_empty() && x.azione_id.is_empty() && x.voce.is_empty() && x.attesa == -1));
    }

    /// T11: una corsa con una fine assurda (file manomesso) non manda in panico il testo dell'ora.
    #[test]
    fn ora_di_fine_non_va_in_panico() {
        let t = t0();
        let base = avvia(Modalita::Lavoro, predefinite(Modalita::Lavoro), t);
        for fine_ms in [i64::MAX, i64::MAX - 1, t.unix_ms + 100_000 * 365 * 24 * ORA, i64::MIN, 0] {
            let c = Corsa { tempo: Tempo::Corre { fine_ms }, ..base };
            let testo = ora_di_fine(&c, t);
            assert!(testo.contains(':'), "{fine_ms}: {testo}");
        }
        for rimasto_ms in [i64::MAX, i64::MIN, -1] {
            let c = Corsa { tempo: Tempo::Pausa { rimasto_ms }, ..base };
            assert!(ora_di_fine(&c, t).contains(':'), "{rimasto_ms}");
            let _ = riassunto(Modalita::Lavoro, &c.regole, Some(&c), t);
            let _ = attivita(Some(&c), t, Instant::now());
        }
        let lontano = Corsa { tempo: Tempo::Corre { fine_ms: i64::MAX }, ..base };
        let _ = attivita(Some(&lontano), t, Instant::now());
    }

    fn quattro(f: impl Fn(Modalita) -> Regole) -> [Regole; 4] {
        Modalita::TUTTE.map(f)
    }

    fn di_serie() -> [Regole; 4] {
        quattro(predefinite)
    }

    /// Una corsa salvata da `fine_ms`/`rimasto_ms`, con le regole di Lavoro.
    fn salvata(id: &str, fine_ms: Option<i64>, rimasto_ms: Option<i64>, durata_ms: i64) -> ConfigFocus {
        ConfigFocus {
            corsa: Some(ConfigCorsa {
                id: id.into(),
                fine_ms,
                rimasto_ms,
                durata_ms,
                blocca: true,
                solo_claude: true,
                musica: true,
                minuti: Some(50),
                fino_alle: None,
                extra: Extra::new(),
            }),
            ..Default::default()
        }
    }

    #[test]
    fn andata_e_ritorno() {
        let t = t0();
        let mut regole = di_serie();
        regole[0] = Regole { durata: Durata::Minuti(90), blocca: false, ..regole[0] };
        regole[2] = Regole { durata: Durata::FinoAlle(6 * 60 + 30), musica: true, ..regole[2] };
        let ascolta = |c: &Corsa| -> Corsa {
            let mut cfg = ConfigFocus::default();
            in_config(Modalita::Studio, &regole, Some(c), &mut cfg);
            // Passa dal JSON, come sul disco.
            let cfg: ConfigFocus = serde_json::from_str(&serde_json::to_string(&cfg).unwrap()).unwrap();
            for (m, r) in Modalita::TUTTE.iter().zip(&regole) {
                assert_eq!(regole_da_config(&cfg, *m), *r, "{m:?}");
            }
            assert_eq!(scelta_da_config(&cfg), Modalita::Studio);
            corsa_da_config(&cfg, t.unix_ms).expect("la corsa torna")
        };
        // Lavoro che corre.
        let lavoro = avvia(Modalita::Lavoro, regole[0], t);
        assert_eq!(ascolta(&lavoro), lavoro);
        // In pausa.
        let in_pausa = pausa(lavoro, t.unix_ms + 10 * MIN);
        assert_eq!(
            corsa_da_config(
                &{
                    let mut cfg = ConfigFocus::default();
                    in_config(Modalita::Lavoro, &regole, Some(&in_pausa), &mut cfg);
                    cfg
                },
                t.unix_ms + 10 * MIN
            ),
            Some(in_pausa)
        );
        // Gioco: `nascondi` non si salva ma torna.
        let gioco = avvia(Modalita::Gioco, regole[3], t);
        assert!(gioco.regole.nascondi);
        let tornata = ascolta(&gioco);
        assert!(tornata.regole.nascondi, "il Gioco torna con la pillola che si ritira");
        assert_eq!(tornata, gioco);
        // Il Sonno (fino alle) con le regole cambiate.
        let notte = adesso(alle(12, 15, 23, 0), scarto_fisso);
        let sonno = avvia(Modalita::Sonno, regole[2], notte);
        let mut cfg = ConfigFocus::default();
        in_config(Modalita::Sonno, &regole, Some(&sonno), &mut cfg);
        assert_eq!(corsa_da_config(&cfg, notte.unix_ms), Some(sonno));
        // Senza corsa: nessuna corsa.
        let mut cfg = ConfigFocus::default();
        in_config(Modalita::Lavoro, &regole, None, &mut cfg);
        assert_eq!(corsa_da_config(&cfg, t.unix_ms), None);
        // Salvare di nuovo senza corsa toglie la precedente.
        in_config(Modalita::Lavoro, &regole, Some(&lavoro), &mut cfg);
        assert!(cfg.corsa.is_some());
        in_config(Modalita::Lavoro, &regole, None, &mut cfg);
        assert!(cfg.corsa.is_none());
    }

    #[test]
    fn predefinite_non_si_salvano() {
        let mut cfg = ConfigFocus::default();
        in_config(Modalita::Lavoro, &di_serie(), None, &mut cfg);
        assert_eq!(cfg, ConfigFocus::default(), "niente da salvare");
        // Un'altra scelta si scrive, e poi anche il ritorno a Lavoro; una di una versione più nuova resta finché
        // non se ne sceglie una di qui.
        for (prima, scelta, dopo) in [
            ("", Modalita::Studio, "studio"),
            ("studio", Modalita::Lavoro, "lavoro"),
            ("lavoro", Modalita::Lavoro, "lavoro"),
            ("meditazione", Modalita::Lavoro, "meditazione"),
            ("meditazione", Modalita::Sonno, "sonno"),
        ] {
            let mut c = ConfigFocus { scelta: prima.into(), ..Default::default() };
            in_config(scelta, &di_serie(), None, &mut c);
            assert_eq!(c.scelta, dopo, "{prima} e {scelta:?}");
        }
        // Una sola cambiata: solo quella si salva.
        let mut regole = di_serie();
        regole[1] = Regole { durata: Durata::Minuti(30), ..regole[1] };
        in_config(Modalita::Lavoro, &regole, None, &mut cfg);
        assert_eq!(cfg.modalita.len(), 1);
        assert_eq!(cfg.modalita[0].id, "studio");
        // Tornata di serie, sparisce.
        in_config(Modalita::Lavoro, &di_serie(), None, &mut cfg);
        assert!(cfg.modalita.is_empty());
    }

    /// H1, Task 1, giro 1 (spec §1.7): su un file scritto da una versione più nuova, cambiare il
    /// Focus tiene le chiavi sconosciute delle modalità (anche di una tornata di serie) e della
    /// corsa che continua, e le modalità che questa versione non conosce, al loro posto. Una corsa
    /// nuova (altro id) riparte senza.
    #[test]
    fn cambiare_il_focus_conserva_chiavi_e_modalita_nuove() {
        let t = t0();
        let mut regole = di_serie();
        regole[0] = Regole { durata: Durata::Minuti(90), ..regole[0] };
        regole[1] = Regole { durata: Durata::Minuti(30), ..regole[1] };
        let lavoro = avvia(Modalita::Lavoro, regole[0], t);
        let mut cfg = ConfigFocus::default();
        in_config(Modalita::Lavoro, &regole, Some(&lavoro), &mut cfg);
        // Ciò che una versione più nuova ha scritto accanto.
        let futuro = |n: i64| -> Extra { serde_json::json!({ "futuro": n }).as_object().unwrap().clone() };
        assert_eq!(cfg.modalita.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), ["lavoro", "studio"]);
        cfg.modalita[0].extra = futuro(1);
        cfg.modalita[1].extra = futuro(2);
        let nuova = ConfigModalita { id: "meditazione".into(), minuti: Some(20), extra: futuro(3), ..Default::default() };
        cfg.modalita.insert(1, nuova.clone());
        cfg.corsa.as_mut().unwrap().extra = futuro(4);

        // Lo Studio torna di serie e la corsa va in pausa.
        regole[1] = predefinite(Modalita::Studio);
        in_config(Modalita::Studio, &regole, Some(&pausa(lavoro, t.unix_ms + MIN)), &mut cfg);
        let ids: Vec<&str> = cfg.modalita.iter().map(|m| m.id.as_str()).collect();
        assert_eq!(ids, ["lavoro", "meditazione", "studio"], "la nuova al suo posto, lo Studio tiene le sue chiavi");
        assert_eq!(cfg.modalita[0].extra, futuro(1));
        assert_eq!(cfg.modalita[1], nuova, "tale e quale");
        assert_eq!(cfg.modalita[2].extra, futuro(2));
        assert_eq!(regole_da_config(&cfg, Modalita::Studio), predefinite(Modalita::Studio), "ma con le regole di serie");
        assert_eq!(cfg.corsa.as_ref().unwrap().extra, futuro(4), "la stessa corsa tiene le sue chiavi");

        // Una corsa nuova di un'altra modalità parte senza.
        let gioco = avvia(Modalita::Gioco, regole[3], t);
        in_config(Modalita::Gioco, &regole, Some(&gioco), &mut cfg);
        assert!(cfg.corsa.as_ref().unwrap().extra.is_empty());

        // La corsa di una modalità sconosciuta (qui non si vede né corre) resta finché non ne parte
        // una di qui.
        let altrove = ConfigCorsa { id: "meditazione".into(), fine_ms: Some(1), durata_ms: 5, extra: futuro(5), ..Default::default() };
        cfg.corsa = Some(altrove.clone());
        in_config(Modalita::Lavoro, &regole, None, &mut cfg);
        assert_eq!(cfg.corsa.as_ref(), Some(&altrove));
        in_config(Modalita::Gioco, &regole, Some(&gioco), &mut cfg);
        assert_eq!(cfg.corsa.as_ref().map(|s| s.id.as_str()), Some("gioco"));
    }

    /// C7: `in_config` scrive solo `scelta`, `modalita` e `corsa`; guardiano e conteggi del giorno
    /// (G3.1), che non scrive, restano identici a prima.
    #[test]
    fn salvare_il_focus_non_tocca_il_guardiano() {
        use casa_core::config::{ConfigGuardiano, ConfigOggi};
        let guardiano = ConfigGuardiano {
            sempre: true,
            siti: Some(vec!["youtube".into(), "x".into()]),
            parole: "serie, tv".into(),
            respiro: 10,
            permesso_min: 30,
            extra: Extra::new(),
        };
        let oggi = ConfigOggi { data: "2026-12-15".into(), fermate: 3, indietro: 2, comunque: 1, extra: Extra::new() };
        let mut cfg = ConfigFocus {
            scelta: "gioco".into(),
            guardiano: guardiano.clone(),
            oggi: oggi.clone(),
            ..Default::default()
        };
        let regole = di_serie().map(|r| Regole { blocca: !r.blocca, ..r });
        in_config(Modalita::Sonno, &regole, None, &mut cfg);
        assert_eq!(cfg.scelta, "sonno", "in_config ha scritto davvero");
        assert_eq!(cfg.modalita.len(), 4, "e anche le regole");
        assert_eq!(cfg.guardiano, guardiano);
        assert_eq!(cfg.oggi, oggi);
    }

    #[test]
    fn configurazione_strana_riportata_nei_limiti() {
        let t = t0();
        let con = |id: &str, minuti: Option<u32>, fino_alle: Option<u32>| ConfigFocus {
            modalita: vec![ConfigModalita { id: id.into(), minuti, fino_alle, blocca: true, solo_claude: true, musica: true, extra: Extra::new() }],
            ..Default::default()
        };
        assert_eq!(regole_da_config(&con("lavoro", Some(0), None), Modalita::Lavoro).durata, Durata::Minuti(5));
        assert_eq!(regole_da_config(&con("lavoro", Some(100_000), None), Modalita::Lavoro).durata, Durata::Minuti(600));
        assert_eq!(regole_da_config(&con("lavoro", Some(u32::MAX), None), Modalita::Lavoro).durata, Durata::Minuti(600));
        assert_eq!(regole_da_config(&con("sonno", None, Some(2000)), Modalita::Sonno).durata, Durata::FinoAlle(1410));
        assert_eq!(regole_da_config(&con("sonno", None, Some(u32::MAX)), Modalita::Sonno).durata, Durata::FinoAlle(1410));
        // Senza minuti né ora di fine: la durata di serie.
        assert_eq!(regole_da_config(&con("studio", None, None), Modalita::Studio).durata, Durata::Minuti(25));
        // Un id sconosciuto si ignora; le altre modalità restano di serie.
        let strana = con("boh", Some(10), None);
        for m in Modalita::TUTTE {
            assert_eq!(regole_da_config(&strana, m), predefinite(m));
        }
        // Il Gioco dalla configurazione si ritira comunque (non si salva).
        assert!(regole_da_config(&con("gioco", Some(30), None), Modalita::Gioco).nascondi);
        // Scelta sconosciuta o vuota: Lavoro.
        for scelta in ["boh", "", "LAVORO", "sonno "] {
            assert_eq!(scelta_da_config(&ConfigFocus { scelta: scelta.into(), ..Default::default() }), Modalita::Lavoro, "{scelta:?}");
        }
        assert_eq!(scelta_da_config(&ConfigFocus { scelta: "gioco".into(), ..Default::default() }), Modalita::Gioco);
        // Corsa: né fine né rimasto, o tutti e due: nulla.
        assert_eq!(corsa_da_config(&salvata("lavoro", None, None, 50 * MIN), t.unix_ms), None);
        assert_eq!(corsa_da_config(&salvata("lavoro", Some(t.unix_ms + 10 * MIN), Some(10 * MIN), 50 * MIN), t.unix_ms), None);
        // Id della corsa sconosciuto.
        assert_eq!(corsa_da_config(&salvata("boh", Some(t.unix_ms + 10 * MIN), None, 50 * MIN), t.unix_ms), None);
        // Fine oltre adesso + 34 h + 1 min: scartata; a 34 h + 1 min giusti ancora no.
        let tetto = 34 * ORA;
        assert_eq!(corsa_da_config(&salvata("lavoro", Some(t.unix_ms + tetto + MIN + 1), None, tetto), t.unix_ms), None);
        assert!(corsa_da_config(&salvata("lavoro", Some(t.unix_ms + tetto + MIN), None, tetto), t.unix_ms).is_some());
        // Un Sonno con 23 h 59 min rimasti: vale.
        let sonno = ConfigFocus {
            corsa: Some(ConfigCorsa {
                id: "sonno".into(),
                fine_ms: Some(t.unix_ms + 23 * ORA + 59 * MIN),
                durata_ms: 24 * ORA,
                blocca: false,
                solo_claude: true,
                musica: false,
                fino_alle: Some(420),
                ..Default::default()
            }),
            ..Default::default()
        };
        let c = corsa_da_config(&sonno, t.unix_ms).expect("il Sonno vale");
        assert_eq!(c.modalita, Modalita::Sonno);
        assert_eq!(c.regole.durata, Durata::FinoAlle(420));
        assert_eq!(rimasto_ms(&c, t.unix_ms), 23 * ORA + 59 * MIN);
        // Corsa in pausa con valori fuori misura.
        assert_eq!(corsa_da_config(&salvata("lavoro", None, Some(0), 50 * MIN), t.unix_ms), None);
        assert_eq!(corsa_da_config(&salvata("lavoro", None, Some(tetto + 1), tetto), t.unix_ms), None);
        assert!(corsa_da_config(&salvata("lavoro", None, Some(40 * MIN), 50 * MIN), t.unix_ms).is_some());
        // Le regole della corsa salvata si riportano nei limiti come le altre.
        let mut fuori = salvata("lavoro", Some(t.unix_ms + 10 * MIN), None, 50 * MIN);
        fuori.corsa.as_mut().unwrap().minuti = Some(0);
        assert_eq!(corsa_da_config(&fuori, t.unix_ms).unwrap().regole.durata, Durata::Minuti(5));
    }

    #[test]
    fn corsa_finita_non_riprende() {
        let t = t0().unix_ms;
        let c = salvata("lavoro", Some(t - 1), None, 50 * MIN);
        assert_eq!(corsa_da_config(&c, t), None, "finita da un millisecondo");
        assert_eq!(corsa_da_config(&salvata("lavoro", Some(t), None, 50 * MIN), t), None, "finisce proprio adesso");
        assert_eq!(corsa_da_config(&salvata("lavoro", Some(t - 5 * ORA), None, 50 * MIN), t), None);
        assert!(corsa_da_config(&salvata("lavoro", Some(t + 1), None, 50 * MIN), t).is_some(), "manca un millisecondo");
    }

    /// T11: valori estremi (i64::MAX, i64::MIN, negativi, incoerenti) si scartano senza panico.
    #[test]
    fn corsa_estrema_si_scarta_senza_panico() {
        let t = t0().unix_ms;
        let estremi = [i64::MAX, i64::MAX - 1, i64::MIN, i64::MIN + 1, -1, 0, 1, -50 * MIN, TETTO_MS, TETTO_MS + 1];
        for adesso_ms in [t, 0, -1, i64::MAX, i64::MIN] {
            for &fine in &estremi {
                for &durata in &estremi {
                    let esiti = [
                        corsa_da_config(&salvata("lavoro", Some(fine), None, durata), adesso_ms),
                        corsa_da_config(&salvata("lavoro", None, Some(fine), durata), adesso_ms),
                    ];
                    for c in esiti.into_iter().flatten() {
                        // Una corsa accettata è sempre sensata: dura al più il tetto più la tolleranza.
                        assert!(rimasto_ms(&c, adesso_ms) <= TETTO_MS + MIN, "{adesso_ms} {fine} {durata}");
                        assert!(c.durata_ms > 0 && c.durata_ms <= TETTO_MS);
                        // E il testo si compone senza panico.
                        let a = Adesso { unix_ms: adesso_ms, ..t0() };
                        let _ = riassunto(c.modalita, &c.regole, Some(&c), a);
                    }
                }
            }
        }
        // I casi chiari.
        assert_eq!(corsa_da_config(&salvata("lavoro", Some(i64::MAX), None, 50 * MIN), t), None, "fine nel futuro lontanissimo");
        assert_eq!(corsa_da_config(&salvata("lavoro", Some(i64::MIN), None, 50 * MIN), t), None, "fine nel passato lontanissimo");
        assert_eq!(corsa_da_config(&salvata("lavoro", Some(t + 10 * MIN), None, i64::MAX), t), None, "durata oltre il tetto");
        assert_eq!(corsa_da_config(&salvata("lavoro", Some(t + 10 * MIN), None, i64::MIN), t), None, "durata negativa");
        assert_eq!(corsa_da_config(&salvata("lavoro", Some(t + 10 * MIN), None, -5), t), None);
        assert_eq!(corsa_da_config(&salvata("lavoro", Some(t + 10 * MIN), None, 0), t), None, "durata zero");
        assert_eq!(
            corsa_da_config(&salvata("lavoro", Some(t + 30 * MIN), None, 5 * MIN), t),
            None,
            "fine prima dell'inizio: l'inizio sarebbe nel futuro"
        );
        assert_eq!(corsa_da_config(&salvata("lavoro", None, Some(i64::MAX), 50 * MIN), t), None);
        assert_eq!(corsa_da_config(&salvata("lavoro", None, Some(i64::MIN), 50 * MIN), t), None);
        assert_eq!(corsa_da_config(&salvata("lavoro", None, Some(-1), 50 * MIN), t), None);
        assert_eq!(corsa_da_config(&salvata("lavoro", Some(i64::MIN), None, 50 * MIN), i64::MAX), None, "sottrazione in overflow");
        assert_eq!(corsa_da_config(&salvata("lavoro", Some(i64::MAX), None, 50 * MIN), i64::MIN), None, "sottrazione in overflow");
    }
}
