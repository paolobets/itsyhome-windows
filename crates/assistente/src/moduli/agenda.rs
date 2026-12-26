//! L'Agenda (H3, Task 5; spec §4.7): che cosa dicono carta, pillola e avviso degli impegni letti da
//! Google. Tutto puro: l'ora e il fuso li dà chi chiama ([`Locale`]); le letture stanno in
//! `ponte::con_google`, la vita del modulo in `ponte::con_agenda`.
//!
//! I contenuti (titoli, nomi e id dei calendari, link) vivono solo in memoria e non stanno in nessun
//! `Debug` (H3-7). I testi sono ripuliti prima di arrivare qui fuori (H3-9); un link si apre solo se
//! passa da [`link_ammesso`], ricontrollato al clic (D19).

use super::registro::MOTIVO_AVVIO;
use super::{azione_sul_testo, riga, Azione, Riassunto, Tono, AGENDA, R1};
use crate::arbitro::Attivita;
use crate::ponte::con_google::StatoGoogle;
use api_google::{CalendarioLetto, ErroreGoogle, EventoLetto, QuandoLetto};
use chrono::{Datelike, NaiveDate, NaiveDateTime, Timelike};
use gestione_protocollo::testo_pulito;
use std::collections::HashSet;
use std::time::Instant;
use url::Url;

/// L'ora locale di un istante Unix. È una funzione, non uno scarto fisso: con l'ora legale due eventi
/// della stessa settimana hanno scarti diversi.
pub type Locale<'a> = &'a dyn Fn(i64) -> NaiveDateTime;

/// «Apri»: l'impegno della carta in Google Calendar.
pub const APRI: &str = "agenda.apri";
/// «Collega» (o «Ricollega»): Impostazioni › Account Google.
pub const COLLEGA: &str = "agenda.collega";
/// «Riprova»: una lettura subito.
pub const RIPROVA: &str = "agenda.riprova";

/// Quanto un impegno resta in vista dopo l'inizio sulla carta, e prima dell'inizio nella pillola.
const DIECI_MINUTI: i64 = 10 * 60;
/// Con «Avvisami all'inizio»: l'avviso non parte oltre questo ritardo, e la voce resta fino a `VOCE_DOPO`.
const RITARDO_ALL_INIZIO: i64 = 2 * 60;
const VOCE_DOPO: i64 = 5 * 60;
/// I giorni che si leggono e che la pagina mostra, oggi compreso.
pub const GIORNI: u64 = 6;
/// Gli eventi tenuti e la lunghezza dei testi che arrivano da Google.
const MAX_EVENTI: usize = 200;
const MAX_TITOLO: usize = 200;
const MAX_CALENDARIO: usize = 60;
/// I limiti del contratto: la riga della carta e il nome nella pillola (`r0`).
const MAX_SEC: usize = 22;
const MAX_PILLOLA: usize = 24;
const MAX_LINK: usize = 2048;

pub(super) const NON_RAGGIUNGO: &str = "Non raggiungo Google";
/// L'accesso vale e il permesso c'è, ma Google risponde 403: di solito l'API non è attiva nel progetto.
const RIFIUTA: &str = "Google rifiuta la lettura";
pub(super) const CALENDAR_API: &str = "Google Calendar API";

/// Perché Google non dà i dati.
pub(super) fn perche_fuori(errore: &ErroreGoogle) -> &'static str {
    if *errore == ErroreGoogle::Negato { RIFIUTA } else { NON_RAGGIUNGO }
}

/// Che cosa controllare quando Google rifiuta; vuoto per gli altri errori.
pub(super) fn che_cosa_controllare(errore: &ErroreGoogle, api: &str) -> String {
    if *errore != ErroreGoogle::Negato {
        return String::new();
    }
    format!("Controlla che nel progetto su Google Cloud sia attiva {api}, poi riprova.")
}

/// La carta senza nemmeno i dati di prima, col «Riprova» del modulo. `api`: quella da cui dipende.
pub(super) fn fuori_senza_dati(errore: &ErroreGoogle, api: &str, riprova: &'static str) -> Riassunto {
    let perche = perche_fuori(errore);
    let r = Riassunto {
        tono: Tono::Fermo,
        titolo: "Non raggiungibile".into(),
        azione: azione(riprova, "Riprova", "collegamenti"),
        ..Riassunto::primo_avvio(perche)
    };
    if *errore != ErroreGoogle::Negato {
        return r;
    }
    let intera = che_cosa_controllare(errore, api).trim_end_matches('.').to_owned();
    Riassunto { titolo: "Google rifiuta".into(), sec: "API da attivare ›".into(), sec_intera: intera, ..r }
}
const DA_RICOLLEGARE: &str = "Google da ricollegare";

/// Un impegno, ripulito. `n` è il numero con cui lo nominano voci e carte (D19): resta lo stesso fra
/// una lettura e l'altra (lo tiene `con_agenda`).
#[derive(Clone, PartialEq)]
pub struct Evento {
    pub n: u32,
    pub chiave: Chiave,
    pub titolo: String,
    /// Il nome del calendario; vuoto se Google non lo dice.
    pub calendario: String,
    pub quando: QuandoLetto,
    link: Option<Url>,
}

/// Che cosa fa di un impegno «lo stesso»: spostato, è un altro (D16).
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct Chiave {
    pub calendario: String,
    pub id: String,
    /// Per un evento di tutto il giorno la mezzanotte locale del primo giorno.
    pub inizio: i64,
}

/// Un avviso da mettere in attesa.
pub struct Avviso {
    pub n: u32,
    pub chiave: Chiave,
    pub titolo: String,
    pub dettaglio: String,
    /// Quando la voce si toglie.
    pub fino: i64,
}

impl std::fmt::Debug for Evento {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Evento").field("n", &self.n).field("quando", &self.quando).finish_non_exhaustive()
    }
}

impl std::fmt::Debug for Chiave {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Chiave(…)")
    }
}

impl std::fmt::Debug for Avviso {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Avviso").field("n", &self.n).finish_non_exhaustive()
    }
}

/// Il primo istante del giorno, nell'ora locale. Si cerca per bisezione: [`Locale`] va solo da Unix a
/// locale, e un giorno può durare 23 o 25 ore.
pub fn mezzanotte(giorno: NaiveDate, l: Locale) -> i64 {
    // Nessun fuso dista da UTC più di 14 ore.
    let utc = giorno.and_time(chrono::NaiveTime::MIN).and_utc().timestamp();
    let (mut prima, mut dopo) = (utc - 15 * 3600, utc + 15 * 3600);
    while dopo - prima > 1 {
        let mezzo = prima + (dopo - prima) / 2;
        if l(mezzo).date() >= giorno {
            dopo = mezzo;
        } else {
            prima = mezzo;
        }
    }
    dopo
}

/// Al più `massimo` caratteri, con «…» in fondo se il testo è più lungo.
fn corto(testo: &str, massimo: usize) -> String {
    if testo.chars().count() <= massimo {
        return testo.to_owned();
    }
    let inizio: String = testo.chars().take(massimo - 1).collect();
    format!("{}…", inizio.trim_end())
}

/// `https`, un host di Google Calendar, niente porta né utente, al più 2048 caratteri.
pub fn link_ammesso(s: &str) -> Option<Url> {
    if s.len() > MAX_LINK {
        return None;
    }
    let u = Url::parse(s).ok()?;
    let di_google = matches!(u.host_str(), Some("www.google.com" | "calendar.google.com"));
    let pulito = u.port().is_none() && u.username().is_empty() && u.password().is_none();
    (u.scheme() == "https" && di_google && pulito && u.as_str().len() <= MAX_LINK).then_some(u)
}

/// Gli eventi letti, ripuliti e in ordine d'inizio, numerati da 1; al più 200, ognuno una volta.
pub fn eventi_da(letti: Vec<(CalendarioLetto, Vec<EventoLetto>)>, l: Locale) -> Vec<Evento> {
    let mut eventi = Vec::new();
    for (c, letti) in letti {
        let calendario = corto(&testo_pulito(&c.nome), MAX_CALENDARIO);
        for EventoLetto { id, titolo, quando, link } in letti {
            let inizio = match quando {
                QuandoLetto::Ore { inizio, .. } => inizio,
                QuandoLetto::Giorni { dal, .. } => mezzanotte(dal, l),
            };
            let titolo = match corto(&testo_pulito(&titolo), MAX_TITOLO) {
                t if t.is_empty() => "(senza titolo)".to_owned(),
                t => t,
            };
            eventi.push(Evento {
                n: 0,
                chiave: Chiave { calendario: c.id.testo().to_owned(), id, inizio },
                titolo,
                calendario: calendario.clone(),
                quando,
                link: link.as_deref().and_then(link_ammesso),
            });
        }
    }
    eventi.sort_by(|a, b| (a.chiave.inizio, &a.titolo).cmp(&(b.chiave.inizio, &b.titolo)));
    let mut visti = HashSet::new();
    eventi.retain(|e| visti.insert(e.chiave.clone()));
    eventi.truncate(MAX_EVENTI);
    for (n, e) in (1..).zip(&mut eventi) {
        e.n = n;
    }
    eventi
}

impl Evento {
    /// Il link da aprire, ricontrollato (D19).
    pub fn link(&self) -> Option<Url> {
        self.link.as_ref().and_then(|u| link_ammesso(u.as_str()))
    }

    #[cfg(test)]
    pub(crate) fn metti_link_di_prova(&mut self, link: &str) {
        self.link = Url::parse(link).ok();
    }

    /// Inizio e fine di un impegno con l'ora; `None` se dura tutto il giorno.
    pub(super) fn ore(&self) -> Option<(i64, i64)> {
        match self.quando {
            QuandoLetto::Ore { inizio, fine } => Some((inizio, fine.max(inizio))),
            QuandoLetto::Giorni { .. } => None,
        }
    }

    /// Sta (anche) in quel giorno locale, e non è finito.
    pub(super) fn nel_giorno(&self, giorno: NaiveDate, adesso: i64, l: Locale) -> bool {
        match self.quando {
            QuandoLetto::Ore { .. } => self.ore().is_some_and(|(inizio, fine)| {
                // La fine non è compresa: chi finisce a mezzanotte non arriva al giorno dopo.
                let ultimo = (fine - 1).max(inizio);
                ultimo >= adesso && (l(inizio).date()..=l(ultimo).date()).contains(&giorno)
            }),
            QuandoLetto::Giorni { dal, al } => (dal..al).contains(&giorno),
        }
    }

    /// Il giorno in cui sta sulla carta, visto da `oggi`; `None` se non ci sta più.
    fn giorno_in_carta(&self, adesso: i64, oggi: NaiveDate, l: Locale) -> Option<NaiveDate> {
        match self.quando {
            QuandoLetto::Ore { inizio, fine } => {
                let in_vista = fine.max(inizio + 1) > adesso && adesso < inizio + DIECI_MINUTI;
                in_vista.then(|| l(inizio).date().max(oggi))
            }
            QuandoLetto::Giorni { dal, al } => (al > oggi).then(|| dal.max(oggi)),
        }
    }
}

pub(super) fn hh_mm(t: NaiveDateTime) -> String {
    format!("{:02}:{:02}", t.hour(), t.minute())
}

/// D14: giorno per giorno, prima quelli con l'ora (non finiti, né iniziati da più di 10 minuti), poi uno
/// di tutto il giorno.
pub fn della_carta<'a>(e: &'a [Evento], adesso: i64, l: Locale) -> Option<&'a Evento> {
    primo(e.iter(), adesso, l)
}

/// Il prossimo impegno per la pagina e la ricerca: quello della carta, ma uno di tutto il giorno già
/// cominciato non è «prossimo».
pub(super) fn prossimo<'a>(e: &'a [Evento], adesso: i64, l: Locale) -> Option<&'a Evento> {
    let oggi = l(adesso).date();
    primo(e.iter().filter(|e| !matches!(e.quando, QuandoLetto::Giorni { dal, .. } if dal <= oggi)), adesso, l)
}

fn primo<'a>(e: impl Iterator<Item = &'a Evento>, adesso: i64, l: Locale) -> Option<&'a Evento> {
    let oggi = l(adesso).date();
    e.filter_map(|e| e.giorno_in_carta(adesso, oggi, l).map(|g| ((g, e.ore().is_none(), e.chiave.inizio), e)))
        .min_by_key(|(posto, _)| *posto)
        .map(|(_, e)| e)
}

/// D14: da 10 minuti prima fino alla fine. Uno che sta per iniziare passa davanti a quello in corso; fra
/// due in corso vince quello iniziato per ultimo.
pub fn in_pillola(e: &[Evento], adesso: i64) -> Option<&Evento> {
    e.iter()
        .filter_map(|e| e.ore().map(|(inizio, fine)| (inizio, fine, e)))
        .filter(|(inizio, fine, _)| inizio - DIECI_MINUTI <= adesso && adesso < *fine)
        .min_by_key(|(inizio, _, _)| if *inizio > adesso { (false, inizio - adesso) } else { (true, adesso - inizio) })
        .map(|(_, _, e)| e)
}

/// L'impegno della pillola come attività dell'arbitro: «Riunione SAL · 15:00», senza cronometro.
pub fn attivita(e: &[Evento], adesso: i64, ora: Instant, l: Locale) -> Option<Attivita> {
    let e = in_pillola(e, adesso)?;
    let da_ora = std::time::Duration::from_secs(e.chiave.inizio.abs_diff(adesso));
    let iniziata = if e.chiave.inizio > adesso { ora.checked_add(da_ora) } else { ora.checked_sub(da_ora) };
    Some(Attivita {
        modulo: AGENDA.id,
        id: format!("agenda.{}", e.n),
        nome: corto(&e.titolo, MAX_PILLOLA),
        resto: hh_mm(l(e.chiave.inizio)),
        dal: None,
        iniziata: iniziata.unwrap_or(ora),
        copertina: false,
        rovescia: None,
    })
}

/// D16: gli avvisi da dare adesso. Mai per un evento di tutto il giorno, mai due volte per la stessa
/// chiave (`gia`), mai a impegno iniziato (con `minuti` = 0, da lì a 2 minuti).
pub fn avvisi_dovuti(e: &[Evento], gia: &HashSet<Chiave>, minuti: u32, adesso: i64, l: Locale) -> Vec<Avviso> {
    let mut dovuti = Vec::new();
    for e in e {
        let Some((inizio, _)) = e.ore() else { continue };
        let (dal, al, fino) = match i64::from(minuti) * 60 {
            0 => (inizio, inizio + RITARDO_ALL_INIZIO, inizio + VOCE_DOPO),
            prima => (inizio - prima, inizio - 1, inizio),
        };
        if !(dal..=al).contains(&adesso) || gia.contains(&e.chiave) {
            continue;
        }
        // I minuti veri, per eccesso: isola può essere partita a finestra già aperta.
        let quando = if minuti == 0 { "Adesso".to_owned() } else { format!("Tra {} min", (inizio - adesso + 59) / 60) };
        let ore = format!("Alle {}", hh_mm(l(inizio)));
        dovuti.push(Avviso {
            n: e.n,
            chiave: e.chiave.clone(),
            titolo: format!("{quando} · {}", e.titolo),
            dettaglio: if e.calendario.is_empty() { ore } else { format!("{ore} · {}", e.calendario) },
            fino,
        });
    }
    dovuti
}

/// Il prossimo istante in cui carta, pillola o avvisi possono cambiare da soli; senza eventi nessuno.
pub fn prossimo_cambio(e: &[Evento], minuti: u32, adesso: i64, l: Locale) -> Option<i64> {
    if e.is_empty() {
        return None;
    }
    let domani = l(adesso).date().succ_opt().map(|g| mezzanotte(g, l));
    let dopo_l_inizio = if minuti == 0 { VOCE_DOPO } else { 0 };
    e.iter()
        .filter_map(Evento::ore)
        .flat_map(|(inizio, fine)| {
            [inizio - i64::from(minuti) * 60, inizio - DIECI_MINUTI, inizio, inizio + dopo_l_inizio, inizio + DIECI_MINUTI, fine]
        })
        .chain(domani)
        .filter(|t| *t > adesso)
        .min()
}

/// Quanti impegni restano oggi, per la testata della pagina: tanti quante le sue righe.
fn fatto_di_oggi(e: &[Evento], adesso: i64, l: Locale) -> String {
    let oggi = l(adesso).date();
    match e.iter().filter(|e| e.nel_giorno(oggi, adesso, l)).count() {
        0 => "Nessun impegno oggi".into(),
        1 => "1 impegno oggi".into(),
        n => format!("{n} impegni oggi"),
    }
}

fn azione(id: &'static str, testo: &str, icona: &'static str) -> Option<Azione> {
    Some(Azione { id, testo: testo.into(), icona, delicata: false })
}

/// «oggi», «domani», «lunedì».
pub(super) fn giorno_intero(giorno: NaiveDate, oggi: NaiveDate) -> &'static str {
    match (giorno - oggi).num_days() {
        ..=0 => "oggi",
        1 => "domani",
        _ => ["lunedì", "martedì", "mercoledì", "giovedì", "venerdì", "sabato", "domenica"][giorno.weekday().num_days_from_monday() as usize],
    }
}

/// «oggi», «domani», «lun».
fn nome_del_giorno(giorno: NaiveDate, oggi: NaiveDate) -> &'static str {
    match giorno_intero(giorno, oggi) {
        g @ ("oggi" | "domani") => g,
        g => &g[..3],
    }
}

/// La carta (spec §4.7). A Google non raggiungibile restano i dati di prima, con «Riprova»; da
/// ricollegare anche, finché ci sono (`con_agenda` li toglie a mezzanotte), con «Ricollega».
pub fn riassunto(stato: &StatoGoogle, e: &[Evento], adesso: i64, l: Locale) -> Riassunto {
    let da_collegare = |invito: &str, intero: &str, verbo: &str| Riassunto {
        sec: invito.into(),
        azione: azione(COLLEGA, verbo, "spina"),
        ..Riassunto::primo_avvio(intero)
    };
    let scelto = della_carta(e, adesso, l);
    // Perché i dati sono vecchi, e che cosa si può fare.
    let vecchi = match stato {
        StatoGoogle::DaCollegare => return da_collegare("Collega Google ›", "Google da collegare", "Collega"),
        StatoGoogle::NonAutorizzato => return da_collegare("Autorizza l'Agenda ›", "Agenda da autorizzare", "Ricollega"),
        StatoGoogle::DaRicollegare if scelto.is_none() => return da_collegare("Ricollega Google ›", DA_RICOLLEGARE, "Ricollega"),
        StatoGoogle::DaRicollegare => Some((DA_RICOLLEGARE, azione(COLLEGA, "Ricollega", "spina"))),
        StatoGoogle::PrimaLettura => return Riassunto::primo_avvio(MOTIVO_AVVIO),
        StatoGoogle::Fuori { alle: None, errore } => return fuori_senza_dati(errore, CALENDAR_API, RIPROVA),
        StatoGoogle::Fuori { errore, .. } => Some((perche_fuori(errore), azione(RIPROVA, "Riprova", "collegamenti"))),
        StatoGoogle::Buono { .. } => None,
    };
    let oggi = l(adesso).date();
    let (titolo, numerico, sec, intera) = match scelto {
        None => ("Niente in agenda".to_owned(), false, "nei prossimi giorni".to_owned(), "nei prossimi giorni".to_owned()),
        Some(e) => {
            let inizio = l(e.chiave.inizio);
            let di_oggi = inizio.date() <= oggi;
            let (titolo, numerico) = match e.ore() {
                Some(_) if di_oggi => (hh_mm(inizio), true),
                _ => (nome_del_giorno(inizio.date(), oggi).to_owned(), false),
            };
            // La carta dice solo il giorno: l'ora di un impegno non di oggi la dice Narrator.
            let intera = match e.ore() {
                Some(_) if !di_oggi => format!("{}, alle {}", e.titolo, hh_mm(inizio)),
                _ => e.titolo.clone(),
            };
            (titolo, numerico, corto(&e.titolo, MAX_SEC), intera)
        }
    };
    let tono = if vecchi.is_some() { Tono::Fermo } else { Tono::Calmo };
    let (fatto, azione) = match vecchi {
        Some((perche, azione)) => (perche.to_owned(), azione),
        None => (fatto_di_oggi(e, adesso, l), scelto.filter(|e| e.link.is_some()).and_then(|_| azione(APRI, "Apri", "collegamenti"))),
    };
    Riassunto {
        tono,
        titolo,
        titolo_intero: None,
        titolo_numerico: numerico,
        sec: riga(&sec, azione_sul_testo(tono, azione.is_some())),
        sec_intera: intera,
        azione,
        r1: R1 { fatto, valore: String::new() },
        misura: None,
    }
}

#[cfg(test)]
pub(crate) mod test {
    use super::*;
    use crate::moduli::controlla;
    use api_google::IdCalendario;
    use chrono::{DateTime, Duration, TimeZone, Utc};

    /// Un istante UTC.
    pub(crate) fn utc(a: i32, m: u32, g: u32, h: u32, min: u32) -> i64 {
        Utc.with_ymd_and_hms(a, m, g, h, min, 0).unwrap().timestamp()
    }

    /// Roma senza il fuso del PC: un'ora avanti a UTC, due con l'ora legale (nel 2027 dal 28 marzo al 31
    /// ottobre, alle 01:00 UTC).
    pub(crate) fn roma(t: i64) -> NaiveDateTime {
        let legale = (utc(2027, 3, 28, 1, 0)..utc(2027, 10, 31, 1, 0)).contains(&t);
        DateTime::from_timestamp(t, 0).unwrap().naive_utc() + Duration::hours(if legale { 2 } else { 1 })
    }

    pub(crate) fn ore(id: &str, titolo: &str, inizio: i64, minuti: i64) -> EventoLetto {
        EventoLetto {
            id: id.into(),
            titolo: titolo.into(),
            quando: QuandoLetto::Ore { inizio, fine: inizio + minuti * 60 },
            link: Some(format!("https://www.google.com/calendar/event?eid={id}")),
        }
    }

    pub(crate) fn giorni(id: &str, titolo: &str, dal: (i32, u32, u32), quanti: u64) -> EventoLetto {
        let dal = NaiveDate::from_ymd_opt(dal.0, dal.1, dal.2).unwrap();
        EventoLetto { id: id.into(), titolo: titolo.into(), quando: QuandoLetto::Giorni { dal, al: dal + chrono::Days::new(quanti) }, link: None }
    }

    pub(crate) fn letti(nome: &str, eventi: Vec<EventoLetto>) -> Vec<(CalendarioLetto, Vec<EventoLetto>)> {
        vec![(CalendarioLetto { id: IdCalendario::nuovo("lavoro@example.com").unwrap(), nome: nome.into() }, eventi)]
    }

    fn eventi(v: Vec<EventoLetto>) -> Vec<Evento> {
        eventi_da(letti("Lavoro", v), &roma)
    }

    fn carta(e: &[Evento], adesso: i64) -> Riassunto {
        let r = riassunto(&StatoGoogle::Buono { alle: adesso, saltati: 0 }, e, adesso, &roma);
        controlla("agenda", &r).unwrap_or_else(|x| panic!("{x}"));
        r
    }

    /// (titolo, riga, il titolo è un numero).
    fn testi(r: &Riassunto) -> (&str, &str, bool) {
        (&r.titolo, &r.sec, r.titolo_numerico)
    }

    /// Review 3: le ore sono quelle di ciascun giorno, non quelle dello scarto di adesso.
    #[test]
    fn ora_legale_e_mezzanotte() {
        // Sabato 27/03/2027, ore 10:00 a Roma (UTC+1). Domani torna l'ora legale.
        let sabato = utc(2027, 3, 27, 9, 0);
        let e = eventi(vec![ore("a", "Pranzo", utc(2027, 3, 28, 11, 0), 60)]);
        assert_eq!(testi(&carta(&e, sabato)), ("domani", "Pranzo", false));
        // Domenica alle 12:30 (UTC+2): le 11 UTC sono le 13, non le 12.
        assert_eq!(testi(&carta(&e, utc(2027, 3, 28, 10, 30))), ("13:00", "Pranzo", true));
        let a = &avvisi_dovuti(&e, &HashSet::new(), 10, utc(2027, 3, 28, 10, 50), &roma)[0];
        assert_eq!((a.titolo.as_str(), a.dettaglio.as_str()), ("Tra 10 min · Pranzo", "Alle 13:00 · Lavoro"));

        // Il 31/10/2027 torna l'ora solare: 01:30 e 12:00 UTC sono le 02:30 e le 13:00.
        let e = eventi(vec![ore("n", "Notte", utc(2027, 10, 31, 1, 30), 30), ore("b", "Pranzo", utc(2027, 10, 31, 12, 0), 60)]);
        assert_eq!(testi(&carta(&e, utc(2027, 10, 31, 0, 10))).0, "02:30");
        assert_eq!(testi(&carta(&e, utc(2027, 10, 31, 3, 0))), ("13:00", "Pranzo", true));

        // La mezzanotte locale, anche nei giorni di 23 e di 25 ore.
        for (giorno, attesa) in [
            ((2027, 3, 28), utc(2027, 3, 27, 23, 0)),
            ((2027, 3, 29), utc(2027, 3, 28, 22, 0)),
            ((2027, 10, 31), utc(2027, 10, 30, 22, 0)),
            ((2027, 11, 1), utc(2027, 10, 31, 23, 0)),
        ] {
            assert_eq!(mezzanotte(NaiveDate::from_ymd_opt(giorno.0, giorno.1, giorno.2).unwrap(), &roma), attesa, "{giorno:?}");
        }

        // A cavallo della mezzanotte: 23:30–00:30 di martedì 12/01/2027.
        let e = eventi(vec![ore("c", "Turno", utc(2027, 1, 12, 22, 30), 60)]);
        assert_eq!(testi(&carta(&e, utc(2027, 1, 11, 23, 30))).0, "23:30", "già martedì a Roma");
        assert_eq!(testi(&carta(&e, utc(2027, 1, 11, 22, 30))).0, "domani", "ancora lunedì");
        assert_eq!(in_pillola(&e, utc(2027, 1, 12, 23, 10)).map(|e| e.titolo.as_str()), Some("Turno"), "dopo mezzanotte");
        assert!(in_pillola(&e, utc(2027, 1, 12, 23, 30)).is_none(), "finito");

        // Più giorni interi, da domenica 10 a martedì 12 compresi: oggi finché dura, poi sparisce.
        let e = eventi(vec![giorni("d", "Fiera", (2027, 1, 10), 3)]);
        assert_eq!(e[0].chiave.inizio, utc(2027, 1, 9, 23, 0));
        for (adesso, atteso) in [
            (utc(2027, 1, 7, 9, 0), "dom"),
            (utc(2027, 1, 9, 9, 0), "domani"),
            (utc(2027, 1, 10, 9, 0), "oggi"),
            (utc(2027, 1, 12, 22, 59), "oggi"),
            (utc(2027, 1, 12, 23, 0), "Niente in agenda"),
        ] {
            assert_eq!(testi(&carta(&e, adesso)).0, atteso);
        }
    }

    #[test]
    fn carta_per_ogni_caso() {
        // Lunedì 11/01/2027, ore 14:00 a Roma.
        let adesso = utc(2027, 1, 11, 13, 0);
        let sal = ore("sal", "Riunione SAL", utc(2027, 1, 11, 14, 0), 60);
        let r = carta(&eventi(vec![sal.clone()]), adesso);
        assert_eq!(testi(&r), ("15:00", "Riunione SAL", true));
        assert_eq!((r.tono, r.azione.as_ref().map(|a| (a.id, a.testo.as_str()))), (Tono::Calmo, Some((APRI, "Apri"))));
        assert_eq!(r.r1.fatto, "1 impegno oggi");

        // Il primo con ora vince su quello di tutto il giorno; senza, tocca a lui; poi i giorni dopo.
        let viola = giorni("v", "Compleanno di Viola", (2027, 1, 11), 1);
        let domani = ore("d", "Dentista", utc(2027, 1, 12, 8, 0), 30);
        let mercoledi = ore("m", "Corso", utc(2027, 1, 13, 8, 0), 30);
        let e = eventi(vec![mercoledi.clone(), domani.clone(), viola.clone(), sal.clone()]);
        assert_eq!(testi(&carta(&e, adesso)).0, "15:00");
        assert_eq!(carta(&e, adesso).r1.fatto, "2 impegni oggi");
        let e = eventi(vec![mercoledi.clone(), domani, viola]);
        assert_eq!(testi(&carta(&e, adesso)), ("oggi", "Compleanno di Viola", false));
        assert!(carta(&e, adesso).azione.is_none(), "senza link niente «Apri»");
        let r = carta(&e, utc(2027, 1, 12, 7, 0));
        assert_eq!(testi(&r), ("09:00", "Dentista", true));
        let e = eventi(vec![mercoledi]);
        let r = carta(&e, adesso);
        assert_eq!((testi(&r), r.sec_intera.as_str()), (("mer", "Corso", false), "Corso, alle 09:00"));
        assert_eq!(r.r1.fatto, "Nessun impegno oggi");
        assert_eq!(testi(&carta(&[], adesso)), ("Niente in agenda", "nei prossimi giorni", false));

        // Iniziato da 9 minuti resta, da 11 no: sulla carta passa al prossimo, nella pillola resta.
        let e = eventi(vec![sal, ore("dopo", "Chiamata", utc(2027, 1, 11, 16, 30), 30)]);
        let inizio = utc(2027, 1, 11, 14, 0);
        assert_eq!(testi(&carta(&e, inizio + 9 * 60)).0, "15:00");
        assert_eq!(testi(&carta(&e, inizio + 11 * 60)).0, "17:30");
        let in_vista = |t| in_pillola(&e, t).map(|e| e.titolo.as_str());
        assert_eq!(in_vista(inizio - 10 * 60 - 1), None);
        assert_eq!((in_vista(inizio - 10 * 60), in_vista(inizio + 59 * 60)), (Some("Riunione SAL"), Some("Riunione SAL")));
        assert_eq!(in_vista(inizio + 3600), None);

        // Nessun conto alla rovescia: finché non scatta un cambio previsto la carta non cambia.
        assert_eq!(carta(&e, inizio - 3000), carta(&e, inizio - 60));

        // Due in corso: quello iniziato per ultimo. Uno che sta per iniziare passa davanti.
        let e = eventi(vec![ore("1", "Lungo", inizio, 120), ore("2", "Breve", inizio + 1800, 30), ore("3", "Terzo", inizio + 3600, 30)]);
        let in_vista = |minuti: i64| in_pillola(&e, inizio + minuti * 60).map(|e| e.titolo.as_str());
        assert_eq!([in_vista(5), in_vista(35), in_vista(52), in_vista(95)], [Some("Lungo"), Some("Breve"), Some("Terzo"), Some("Lungo")]);

        let a = attivita(&eventi(vec![ore("l", "Riunione di avanzamento lavori", inizio, 60)]), inizio, Instant::now(), &roma).unwrap();
        assert_eq!((a.modulo, a.nome.as_str(), a.resto.as_str(), a.dal), ("agenda", "Riunione di avanzamento…", "15:00", None));
        assert!(a.nome.chars().count() <= 24);
        // M5: iniziata quando comincia l'impegno, non quando la si guarda.
        let (e, ora) = (eventi(vec![ore("l", "L", inizio, 60)]), Instant::now() + std::time::Duration::from_secs(7200));
        let iniziata = |minuti: i64| attivita(&e, inizio + minuti * 60, ora, &roma).unwrap().iniziata;
        assert_eq!(iniziata(30), ora - std::time::Duration::from_secs(1800));
        assert_eq!(iniziata(-5), ora + std::time::Duration::from_secs(300));
    }

    /// Gli stati dell'account: ognuno ha la sua frase e la sua azione, e sta nella carta.
    #[test]
    fn carta_per_ogni_stato_di_google() {
        let adesso = utc(2027, 1, 11, 13, 0);
        let pieno = eventi(vec![ore("sal", "Riunione SAL", utc(2027, 1, 11, 14, 0), 60)]);
        let fuori = |alle| StatoGoogle::Fuori { alle, errore: ErroreGoogle::Rete };
        let rifiuta = |alle| StatoGoogle::Fuori { alle, errore: ErroreGoogle::Negato };
        for (stato, e, titolo, sec, azione) in [
            (rifiuta(None), &[][..], "Google rifiuta", "API da attivare ›", Some((RIPROVA, "Riprova"))),
            (rifiuta(Some(adesso)), &pieno, "15:00", "Riunione SAL", Some((RIPROVA, "Riprova"))),
            (StatoGoogle::DaCollegare, &[][..], "—", "Collega Google ›", Some((COLLEGA, "Collega"))),
            (StatoGoogle::NonAutorizzato, &[], "—", "Autorizza l'Agenda ›", Some((COLLEGA, "Ricollega"))),
            (StatoGoogle::DaRicollegare, &[], "—", "Ricollega Google ›", Some((COLLEGA, "Ricollega"))),
            (StatoGoogle::DaRicollegare, &pieno, "15:00", "Riunione SAL", Some((COLLEGA, "Ricollega"))),
            (StatoGoogle::PrimaLettura, &[], "—", MOTIVO_AVVIO, None),
            (fuori(None), &[], "Non raggiungibile", NON_RAGGIUNGO, Some((RIPROVA, "Riprova"))),
            (fuori(Some(adesso)), &pieno, "15:00", "Riunione SAL", Some((RIPROVA, "Riprova"))),
            (fuori(Some(adesso)), &[], "Niente in agenda", "nei prossimi giorni", Some((RIPROVA, "Riprova"))),
        ] {
            let r = riassunto(&stato, e, adesso, &roma);
            controlla("agenda", &r).unwrap_or_else(|x| panic!("{stato:?}: {x}"));
            controlla("agenda", &crate::moduli::per_tessera(r.clone())).unwrap_or_else(|x| panic!("{stato:?} in tessera: {x}"));
            assert_eq!((r.titolo.as_str(), r.sec.as_str(), r.azione.as_ref().map(|a| (a.id, a.testo.as_str()))), (titolo, sec, azione), "{stato:?}");
            if matches!(stato, StatoGoogle::Fuori { .. }) {
                let negato = matches!(stato, StatoGoogle::Fuori { errore: ErroreGoogle::Negato, .. });
                assert_eq!((r.tono, r.r1.fatto.as_str()), (Tono::Fermo, if negato { "Google rifiuta la lettura" } else { NON_RAGGIUNGO }));
            }
            if stato == rifiuta(None) {
                assert_eq!(r.sec_intera, "Controlla che nel progetto su Google Cloud sia attiva Google Calendar API, poi riprova");
            }
        }
    }

    /// H3-9: un titolo lo scrive chiunque mandi un invito.
    #[test]
    fn titoli_ostili_ripuliti() {
        let adesso = utc(2027, 1, 11, 13, 0);
        let inizio = utc(2027, 1, 11, 14, 0);
        let lungo = "W".repeat(10_000);
        for (sporco, pulito) in [
            ("SAL\u{202E}gpj.exe", "SALgpj.exe"),
            ("Riga\r\nuno\tdue\u{0}\u{7}", "Riga uno due"),
            ("\u{200B}\u{202E}\u{2066} \n", "(senza titolo)"),
            ("", "(senza titolo)"),
            (lungo.as_str(), ""),
        ] {
            let e = eventi_da(letti(sporco, vec![ore("x", sporco, inizio, 60), giorni("g", sporco, (2027, 1, 12), 1)]), &roma);
            for t in e.iter().flat_map(|e| [&e.titolo, &e.calendario]) {
                assert!(t.chars().count() <= 200 && !t.contains(['\u{202E}', '\u{2066}', '\u{200B}', '\n', '\r', '\0', '\u{7}']));
            }
            assert!(!e[0].titolo.is_empty());
            if !pulito.is_empty() {
                assert_eq!(e[0].titolo, pulito);
            }
            for adesso in [adesso, inizio + 11 * 60] {
                let r = carta(&e, adesso);
                assert!((1..=22).contains(&r.sec.chars().count()), "{}", r.sec.chars().count());
            }
            assert!(attivita(&e, inizio, Instant::now(), &roma).is_some_and(|a| (1..=24).contains(&a.nome.chars().count())));
        }
        // Al più 200 eventi, i primi; lo stesso evento due volte è uno.
        let tanti = (0..300).rev().map(|i| ore(&i.to_string(), "E", inizio + i * 60, 5)).chain([ore("0", "E", inizio, 5)]).collect();
        let e = eventi(tanti);
        assert_eq!((e.len(), e[0].chiave.inizio, e[1].chiave.inizio, e[199].chiave.inizio), (200, inizio, inizio + 60, inizio + 199 * 60));
    }

    /// D16.
    #[test]
    fn avviso_una_volta_sola() {
        let inizio = utc(2027, 1, 11, 14, 0);
        let mut gia = HashSet::new();
        let mut avvisi = |e: &[Evento], minuti: u32, adesso: i64| -> Vec<String> {
            let dovuti = avvisi_dovuti(e, &gia, minuti, adesso, &roma);
            gia.extend(dovuti.iter().map(|a| a.chiave.clone()));
            dovuti.into_iter().map(|a| a.titolo).collect()
        };
        let sal = |titolo: &str, inizio: i64| eventi(vec![ore("sal", titolo, inizio, 60)]);
        assert!(avvisi(&sal("SAL", inizio), 10, inizio - 601).is_empty(), "presto");
        assert_eq!(avvisi(&sal("SAL", inizio), 10, inizio - 600), ["Tra 10 min · SAL"]);
        assert!(avvisi(&sal("SAL", inizio), 10, inizio - 590).is_empty(), "riletto");
        assert!(avvisi(&sal("SAL nuovo", inizio), 10, inizio - 580).is_empty(), "titolo cambiato");
        assert!(avvisi(&sal("SAL", inizio), 15, inizio - 570).is_empty(), "minuti cambiati");
        // Spostato: è un altro impegno. Isola partita dentro la finestra: i minuti veri.
        assert_eq!(avvisi(&sal("SAL", inizio + 1800), 10, inizio + 1800 - 215), ["Tra 4 min · SAL"]);
        // Già iniziato: niente.
        assert!(avvisi(&sal("SAL", inizio + 7200), 10, inizio + 7200).is_empty());

        // «All'inizio»: da lì a 2 minuti.
        assert!(avvisi(&sal("SAL", inizio + 9000), 0, inizio + 9000 - 1).is_empty());
        assert!(avvisi(&sal("SAL", inizio + 9000), 0, inizio + 9000 + 121).is_empty());
        assert_eq!(avvisi(&sal("SAL", inizio + 9000), 0, inizio + 9000 + 3), ["Adesso · SAL"]);

        // Tutto il giorno mai; due alla stessa ora sono due avvisi.
        let e = eventi(vec![giorni("g", "Festa", (2027, 1, 13), 1)]);
        for minuti in [0, 10] {
            assert!((-20..20).all(|m| avvisi(&e, minuti, e[0].chiave.inizio + m * 60).is_empty()));
        }
        let e = eventi(vec![ore("1", "Uno", inizio + 20_000, 30), ore("2", "Due", inizio + 20_000, 30)]);
        assert_eq!(avvisi(&e, 5, inizio + 20_000 - 60), ["Tra 1 min · Due", "Tra 1 min · Uno"]);

        // La voce se ne va all'inizio; se è nata all'inizio, dopo 5 minuti. Senza calendario resta l'ora.
        let e = eventi_da(letti("", vec![ore("a", "A", inizio, 30)]), &roma);
        let a = |minuti, adesso| avvisi_dovuti(&e, &HashSet::new(), minuti, adesso, &roma).remove(0);
        assert_eq!((a(10, inizio - 60).fino, a(0, inizio).fino), (inizio, inizio + 300));
        assert_eq!(a(10, inizio - 60).dettaglio, "Alle 15:00");
    }

    /// Carta, pillola e avviso cambiano solo ai momenti previsti.
    #[test]
    fn prossimo_cambio_in_ordine() {
        let inizio = utc(2027, 1, 11, 14, 0);
        let e = eventi(vec![ore("a", "A", inizio, 60), giorni("g", "G", (2027, 1, 12), 1)]);
        let mut t = inizio - 7200;
        let mut cambi = Vec::new();
        while let Some(poi) = prossimo_cambio(&e, 15, t, &roma) {
            assert!(poi > t);
            cambi.push((poi - inizio) / 60);
            t = poi;
            if cambi.len() == 6 {
                break;
            }
        }
        assert_eq!(cambi, [-15, -10, 0, 10, 60, 540], "avviso, pillola, inizio, carta, fine, mezzanotte");
        assert_eq!(prossimo_cambio(&e, 0, inizio, &roma), Some(inizio + 300), "la voce nata all'inizio");
        assert_eq!(prossimo_cambio(&[], 10, inizio, &roma), None);
        // Fra un cambio e l'altro la carta resta uguale.
        for (da, a) in [(-14, -11), (1, 9), (11, 59), (61, 539)] {
            assert_eq!(carta(&e, inizio + da * 60), carta(&e, inizio + a * 60), "{da}–{a}");
        }
    }

    /// H3-7.
    #[test]
    fn debug_eventi_senza_contenuti() {
        let inizio = utc(2027, 1, 11, 14, 0);
        let e = eventi_da(letti("Calendario segreto", vec![ore("id-segreto", "Titolo segreto", inizio, 60)]), &roma);
        let a = avvisi_dovuti(&e, &HashSet::new(), 10, inizio - 60, &roma);
        assert_eq!((e.len(), a.len()), (1, 1));
        let testo = format!("{e:?} {e:#?} {a:?} {a:#?} {:?} {:?}", e[0].chiave, a[0].chiave);
        for vietato in ["segreto", "example.com", "eid", "google.com", "15:00", &inizio.to_string()] {
            assert!(!testo.contains(vietato), "{vietato}");
        }
    }

    /// H3-9: solo Google Calendar.
    #[test]
    fn link_solo_di_google() {
        for si in ["https://www.google.com/calendar/event?eid=abc", "https://calendar.google.com/calendar/event?eid=abc", "https://www.google.com:443/x"] {
            assert!(link_ammesso(si).is_some(), "{si}");
        }
        let lungo = format!("https://www.google.com/{}", "a".repeat(2048));
        for no in [
            "", "http://www.google.com/x", "https://evil.it", "https://www.google.com.evil.it", "https://www.google.com@evil.it",
            "https://paolo@www.google.com/x", "https://:x@www.google.com/x", "https://www.google.com:8443", "javascript:alert(1)",
            "https://google.com/x", "https://www.google.com./x", "https://evil.it/https://www.google.com", "file:///c:/x", &lungo,
        ] {
            assert!(link_ammesso(no).is_none(), "{no}");
        }
        assert!(link_ammesso("https://www.google.com/a b\"c\n").is_some_and(|u| !u.as_str().contains([' ', '"', '\n'])));
    }
}
